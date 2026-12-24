//! End-to-end integration tests for `forge` covering:
//! - Capabilities, CAS, ByteStream (identity + zstd), ActionCache, Execution
//! - Coherent LRU eviction + AC completeness (including OutputDirectory trees)
//! - Proxy outbound gRPC forwarding + missing local input sync + offline fallback
//! - Dynamic runtime `--env-file` passthrough without daemon restart
//! - S3 zstd round-trip (`ci` mode) and one-way `push-s3` (`server -> S3 -> ci`)

use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use forge::ac::LocalAc;
use forge::cas::LocalCas;
use forge::digest::{DigestKey, hash_bytes};
use forge::proto::{bytestream, longrunning, re};
use forge::push::{PushFilter, push_to_s3};
use forge::s3::{S3Config, S3Store};
use forge::service::{MAX_GRPC_MSG_BYTES, ReBackend, RemoteBacking};
use forge::upstream::UpstreamClient;
use forge::worker::{LocalWorker, WorkerConfig};
use forge::{host_cpu, host_os_family, serve_with_shutdown};
use futures_util::stream;
use http_body_util::{BodyExt as _, Full};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request as HttpRequest, Response as HttpResponse, StatusCode};
use hyper_util::rt::TokioIo;
use prost::Message as _;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tonic::transport::Channel;

struct TestServer {
    addr: SocketAddr,
    backend: Arc<ReBackend>,
    shutdown: Option<oneshot::Sender<()>>,
}

impl Drop for TestServer {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
    }
}

impl TestServer {
    async fn start(
        data_dir: &Path,
        os_family: &str,
        cas_bytes: u64,
        remote: RemoteBacking,
        env_file: Option<std::path::PathBuf>,
    ) -> Self {
        let cas = LocalCas::open(data_dir.to_path_buf(), cas_bytes).unwrap();
        let ac = Arc::new(LocalAc::open(data_dir.to_path_buf(), 64 * 1024 * 1024).unwrap());
        let mut base_env = BTreeMap::new();
        for key in ["PATH", "SystemRoot", "TEMP", "TMP", "PATHEXT", "COMSPEC"] {
            if let Ok(val) = std::env::var(key) {
                base_env.insert(key.to_owned(), val);
            }
        }
        let worker = LocalWorker::new(
            WorkerConfig {
                worker_name: format!("test-{os_family}"),
                os_family: os_family.to_owned(),
                cpu: host_cpu().to_owned(),
                cores: 2,
                memory_kb: 4 * 1024 * 1024,
                work_dir: data_dir.join("work"),
                max_timeout: Duration::from_secs(60),
                entrypoint: None,
                base_env,
                env_file,
            },
            Arc::clone(&cas),
        )
        .unwrap();
        let backend = ReBackend::new(cas, ac, worker, remote);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = oneshot::channel::<()>();
        let b = Arc::clone(&backend);
        tokio::spawn(async move {
            let _ = serve_with_shutdown(listener, b, async move {
                let _ = rx.await;
            })
            .await;
        });
        Self {
            addr,
            backend,
            shutdown: Some(tx),
        }
    }

    async fn channel(&self) -> Channel {
        Channel::from_shared(format!("http://{}", self.addr))
            .unwrap()
            .connect()
            .await
            .unwrap()
    }
}

/// Minimal in-process S3 HTTP server recording objects, headers, and put order.
struct MockS3 {
    endpoint: String,
    objects: Arc<Mutex<HashMap<String, Bytes>>>,
    put_order: Arc<Mutex<Vec<String>>>,
    seen_auth_headers: Arc<Mutex<Vec<String>>>,
}

impl MockS3 {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let objects: Arc<Mutex<HashMap<String, Bytes>>> = Arc::new(Mutex::new(HashMap::new()));
        let put_order: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_auth: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));

        let objects_c = Arc::clone(&objects);
        let put_order_c = Arc::clone(&put_order);
        let seen_auth_c = Arc::clone(&seen_auth);

        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let io = TokioIo::new(stream);
                let objects = Arc::clone(&objects_c);
                let put_order = Arc::clone(&put_order_c);
                let seen_auth = Arc::clone(&seen_auth_c);
                tokio::spawn(async move {
                    let _ = http1::Builder::new()
                        .serve_connection(
                            io,
                            service_fn(move |req: HttpRequest<hyper::body::Incoming>| {
                                let objects = Arc::clone(&objects);
                                let put_order = Arc::clone(&put_order);
                                let seen_auth = Arc::clone(&seen_auth);
                                async move {
                                    if let Some(auth) = req.headers().get("authorization")
                                        && let Ok(s) = auth.to_str()
                                    {
                                        seen_auth.lock().unwrap().push(s.to_owned());
                                    }
                                    let path = req.uri().path().trim_start_matches('/').to_owned();
                                    let resp = match *req.method() {
                                        Method::HEAD => {
                                            let exists =
                                                objects.lock().unwrap().contains_key(&path);
                                            let status = if exists {
                                                StatusCode::OK
                                            } else {
                                                StatusCode::NOT_FOUND
                                            };
                                            HttpResponse::builder()
                                                .status(status)
                                                .body(Full::new(Bytes::new()))
                                                .unwrap()
                                        }
                                        Method::GET => {
                                            let data = objects.lock().unwrap().get(&path).cloned();
                                            match data {
                                                Some(b) => HttpResponse::builder()
                                                    .status(StatusCode::OK)
                                                    .body(Full::new(b))
                                                    .unwrap(),
                                                None => HttpResponse::builder()
                                                    .status(StatusCode::NOT_FOUND)
                                                    .body(Full::new(Bytes::new()))
                                                    .unwrap(),
                                            }
                                        }
                                        Method::PUT => {
                                            let body =
                                                req.into_body().collect().await.unwrap().to_bytes();
                                            objects.lock().unwrap().insert(path.clone(), body);
                                            put_order.lock().unwrap().push(path);
                                            HttpResponse::builder()
                                                .status(StatusCode::OK)
                                                .body(Full::new(Bytes::new()))
                                                .unwrap()
                                        }
                                        _ => HttpResponse::builder()
                                            .status(StatusCode::METHOD_NOT_ALLOWED)
                                            .body(Full::new(Bytes::new()))
                                            .unwrap(),
                                    };
                                    Ok::<_, std::convert::Infallible>(resp)
                                }
                            }),
                        )
                        .await;
                });
            }
        });

        Self {
            endpoint: format!("http://{addr}"),
            objects,
            put_order,
            seen_auth_headers: seen_auth,
        }
    }

    fn store(&self) -> Arc<S3Store> {
        S3Store::new(S3Config {
            endpoint: self.endpoint.clone(),
            bucket: "amux-ci".to_owned(),
            region: "fsn1".to_owned(),
            access_key: "TESTKEY".to_owned(),
            secret_key: "TESTSECRET".to_owned(),
            prefix: String::new(),
            timeout: Duration::from_secs(30),
            max_concurrency: 16,
        })
        .unwrap()
    }
}

fn python_bin() -> String {
    for candidate in ["python3", "python"] {
        if std::process::Command::new(candidate)
            .arg("--version")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
        {
            return candidate.to_owned();
        }
    }
    panic!("python3 or python must be on PATH for forge integration tests");
}

async fn upload_blob(ch: &Channel, bytes: &[u8]) -> DigestKey {
    let digest = hash_bytes(bytes);
    let mut cas =
        re::content_addressable_storage_client::ContentAddressableStorageClient::new(ch.clone())
            .max_decoding_message_size(MAX_GRPC_MSG_BYTES)
            .max_encoding_message_size(MAX_GRPC_MSG_BYTES);
    let resp = cas
        .batch_update_blobs(re::BatchUpdateBlobsRequest {
            instance_name: "main".to_owned(),
            requests: vec![re::batch_update_blobs_request::Request {
                digest: Some(digest.to_proto()),
                data: bytes.to_vec(),
                compressor: re::compressor::Value::Identity as i32,
            }],
            digest_function: re::digest_function::Value::Sha256 as i32,
        })
        .await
        .unwrap()
        .into_inner();
    assert_eq!(resp.responses[0].status.as_ref().unwrap().code, 0);
    digest
}

async fn read_blob(ch: &Channel, digest: &DigestKey) -> Vec<u8> {
    let mut cas =
        re::content_addressable_storage_client::ContentAddressableStorageClient::new(ch.clone());
    let resp = cas
        .batch_read_blobs(re::BatchReadBlobsRequest {
            instance_name: "main".to_owned(),
            digests: vec![digest.to_proto()],
            acceptable_compressors: vec![re::compressor::Value::Identity as i32],
            digest_function: re::digest_function::Value::Sha256 as i32,
        })
        .await
        .unwrap()
        .into_inner();
    assert_eq!(resp.responses[0].status.as_ref().unwrap().code, 0);
    resp.responses[0].data.clone()
}

async fn build_and_upload_action(
    ch: &Channel,
    os_family: &str,
    args: Vec<String>,
    input_files: Vec<(&str, &[u8], bool)>,
    output_paths: Vec<String>,
    salt: &[u8],
) -> DigestKey {
    let mut file_nodes = Vec::new();
    for (name, data, executable) in input_files {
        let d = upload_blob(ch, data).await;
        file_nodes.push(re::FileNode {
            name: name.to_owned(),
            digest: Some(d.to_proto()),
            is_executable: executable,
            node_properties: None,
        });
    }
    file_nodes.sort_by(|a, b| a.name.cmp(&b.name));
    let root_dir = re::Directory {
        files: file_nodes,
        directories: Vec::new(),
        symlinks: Vec::new(),
        node_properties: None,
    };
    let root_digest = upload_blob(ch, &root_dir.encode_to_vec()).await;

    let cmd = re::Command {
        arguments: args,
        environment_variables: Vec::new(),
        output_files: Vec::new(),
        output_directories: Vec::new(),
        platform: Some(re::Platform {
            properties: vec![
                re::platform::Property {
                    name: "OSFamily".to_owned(),
                    value: os_family.to_owned(),
                },
                re::platform::Property {
                    name: "cpu_count".to_owned(),
                    value: "1".to_owned(),
                },
            ],
        }),
        working_directory: String::new(),
        output_paths,
        output_node_properties: Vec::new(),
    };
    let cmd_digest = upload_blob(ch, &cmd.encode_to_vec()).await;

    let action = re::Action {
        command_digest: Some(cmd_digest.to_proto()),
        input_root_digest: Some(root_digest.to_proto()),
        timeout: Some(prost_types::Duration {
            seconds: 30,
            nanos: 0,
        }),
        do_not_cache: false,
        salt: salt.to_vec(),
        platform: None,
    };
    upload_blob(ch, &action.encode_to_vec()).await
}

async fn execute_action(
    ch: &Channel,
    action_digest: &DigestKey,
    skip_cache: bool,
) -> Result<re::ExecuteResponse, tonic::Status> {
    let mut exec = re::execution_client::ExecutionClient::new(ch.clone());
    let mut stream = exec
        .execute(re::ExecuteRequest {
            instance_name: "main".to_owned(),
            skip_cache_lookup: skip_cache,
            action_digest: Some(action_digest.to_proto()),
            ..Default::default()
        })
        .await?
        .into_inner();
    let mut final_op = None;
    while let Some(op) = stream.message().await? {
        if op.done {
            final_op = Some(op);
        }
    }
    let op = final_op.expect("Execute stream must end with done=true Operation");
    match op.result.expect("done Operation must carry result") {
        longrunning::operation::Result::Response(any) => {
            Ok(re::ExecuteResponse::decode(any.value.as_slice()).unwrap())
        }
        longrunning::operation::Result::Error(st) => Err(tonic::Status::new(
            tonic::Code::from_i32(st.code),
            st.message,
        )),
    }
}

#[tokio::test]
async fn server_capabilities_bytestream_execute_and_eviction_completeness() {
    let dir = tempfile::tempdir().unwrap();
    let server = TestServer::start(
        dir.path(),
        host_os_family(),
        64 * 1024 * 1024,
        RemoteBacking::None,
        None,
    )
    .await;
    let ch = server.channel().await;

    // 1. Capabilities
    let mut caps = re::capabilities_client::CapabilitiesClient::new(ch.clone());
    let sc = caps
        .get_capabilities(re::GetCapabilitiesRequest {
            instance_name: "main".to_owned(),
        })
        .await
        .unwrap()
        .into_inner();
    assert!(sc.execution_capabilities.unwrap().exec_enabled);
    assert!(
        sc.cache_capabilities
            .unwrap()
            .digest_functions
            .contains(&(re::digest_function::Value::Sha256 as i32))
    );

    // 2. Chunked ByteStream Write + Read (both identity and zstd)
    let payload: Vec<u8> = (0..1_200_000).map(|i| (i % 251) as u8).collect();
    let d_payload = hash_bytes(&payload);
    let mut bs = bytestream::byte_stream_client::ByteStreamClient::new(ch.clone());
    let resource = format!(
        "main/uploads/u-test/blobs/{}/{}",
        d_payload.hash, d_payload.size
    );
    let chunks: Vec<_> = payload
        .chunks(256 * 1024)
        .enumerate()
        .map(|(idx, slice)| {
            let offset = (idx * 256 * 1024) as i64;
            let finish = offset as usize + slice.len() == payload.len();
            bytestream::WriteRequest {
                resource_name: if idx == 0 {
                    resource.clone()
                } else {
                    String::new()
                },
                write_offset: offset,
                finish_write: finish,
                data: slice.to_vec(),
            }
        })
        .collect();
    let wr = bs.write(stream::iter(chunks)).await.unwrap().into_inner();
    assert_eq!(wr.committed_size, payload.len() as i64);

    let mut read_stream = bs
        .read(bytestream::ReadRequest {
            resource_name: format!("main/blobs/{}/{}", d_payload.hash, d_payload.size),
            read_offset: 0,
            read_limit: 0,
        })
        .await
        .unwrap()
        .into_inner();
    let mut got = Vec::new();
    while let Some(chunk) = read_stream.message().await.unwrap() {
        got.extend_from_slice(&chunk.data);
    }
    assert_eq!(got, payload);

    // 3. Execute action producing both an OutputFile and an OutputDirectory
    let py = python_bin();
    let action = build_and_upload_action(
        &ch,
        host_os_family(),
        vec![
            py,
            "-c".to_owned(),
            "import os; data = open('in.txt').read(); os.makedirs('out_dir/sub', exist_ok=True); open('out.txt', 'w').write(data.upper()); open('out_dir/sub/f.txt', 'w').write('nested')".to_owned(),
        ],
        vec![("in.txt", b"hello world", false)],
        vec!["out.txt".to_owned(), "out_dir".to_owned()],
        b"v1",
    )
    .await;

    let resp1 = execute_action(&ch, &action, false).await.unwrap();
    assert!(!resp1.cached_result);
    let res1 = resp1.result.unwrap();
    assert_eq!(res1.exit_code, 0);
    assert_eq!(res1.output_files.len(), 1);
    assert_eq!(res1.output_directories.len(), 1);

    let out_digest = DigestKey::from_proto(res1.output_files[0].digest.as_ref().unwrap()).unwrap();
    assert_eq!(read_blob(&ch, &out_digest).await, b"HELLO WORLD");

    // 4. Second execute must be an AC hit.
    let resp2 = execute_action(&ch, &action, false).await.unwrap();
    assert!(resp2.cached_result);

    // 5. Evict the output file from CAS -> GetActionResult MUST return NotFound (completeness!).
    server.backend.cas.remove(&out_digest.hash);
    let mut ac_client = re::action_cache_client::ActionCacheClient::new(ch.clone());
    let ac_err = ac_client
        .get_action_result(re::GetActionResultRequest {
            instance_name: "main".to_owned(),
            action_digest: Some(action.to_proto()),
            ..Default::default()
        })
        .await
        .unwrap_err();
    assert_eq!(ac_err.code(), tonic::Code::NotFound);

    // 6. Re-executing regenerates outputs cleanly.
    let resp3 = execute_action(&ch, &action, false).await.unwrap();
    assert!(!resp3.cached_result);
    assert_eq!(read_blob(&ch, &out_digest).await, b"HELLO WORLD");
}

#[tokio::test]
async fn proxy_forwards_remote_os_syncs_local_inputs_and_survives_offline() {
    let upstream_dir = tempfile::tempdir().unwrap();
    let proxy_dir = tempfile::tempdir().unwrap();

    // Upstream server pretends to be "linux-sim"; proxy runs local host OS.
    let upstream = TestServer::start(
        upstream_dir.path(),
        "linux-sim",
        64 * 1024 * 1024,
        RemoteBacking::None,
        None,
    )
    .await;

    let up_client = UpstreamClient::connect_lazy(
        &format!("http://{}", upstream.addr),
        "main".to_owned(),
        "linux-sim".to_owned(),
        16,
    )
    .unwrap();

    let proxy = TestServer::start(
        proxy_dir.path(),
        host_os_family(),
        64 * 1024 * 1024,
        RemoteBacking::Upstream(up_client),
        None,
    )
    .await;
    let proxy_ch = proxy.channel().await;
    let py = python_bin();

    // Action targeting "linux-sim" uploaded ONLY to proxy (upstream does NOT have its inputs!).
    let remote_action = build_and_upload_action(
        &proxy_ch,
        "linux-sim",
        vec![
            py.clone(),
            "-c".to_owned(),
            "open('remote.out', 'w').write('from-upstream:' + open('local_only.txt').read())"
                .to_owned(),
        ],
        vec![("local_only.txt", b"secret-input", false)],
        vec!["remote.out".to_owned()],
        b"remote-1",
    )
    .await;

    // Proxy must sync local_only.txt to upstream, run on upstream, and return outputs!
    let resp = execute_action(&proxy_ch, &remote_action, false)
        .await
        .unwrap();
    let result = resp.result.unwrap();
    assert_eq!(result.exit_code, 0);
    assert_eq!(
        result.execution_metadata.unwrap().worker,
        "test-linux-sim",
        "action must have executed on upstream server"
    );
    let out_digest =
        DigestKey::from_proto(result.output_files[0].digest.as_ref().unwrap()).unwrap();
    // Reading the output through proxy must transparently pull it from upstream!
    assert_eq!(
        read_blob(&proxy_ch, &out_digest).await,
        b"from-upstream:secret-input"
    );

    // Now shut down upstream (simulate going offline / Tailscale drop!).
    drop(upstream);

    // 1. Remote OS action fails cleanly with UNAVAILABLE (no crash).
    let remote_action2 = build_and_upload_action(
        &proxy_ch,
        "linux-sim",
        vec![py.clone(), "-c".to_owned(), "print('hi')".to_owned()],
        vec![],
        vec![],
        b"remote-offline",
    )
    .await;
    let err = execute_action(&proxy_ch, &remote_action2, false)
        .await
        .unwrap_err();
    assert_eq!(err.code(), tonic::Code::Unavailable);

    // 2. Local host OS action STILL succeeds without restarting proxy!
    let local_action = build_and_upload_action(
        &proxy_ch,
        host_os_family(),
        vec![
            py,
            "-c".to_owned(),
            "open('local.out', 'w').write('offline-ok')".to_owned(),
        ],
        vec![],
        vec!["local.out".to_owned()],
        b"local-offline",
    )
    .await;
    let local_resp = execute_action(&proxy_ch, &local_action, false)
        .await
        .unwrap();
    assert_eq!(local_resp.result.as_ref().unwrap().exit_code, 0);
    let local_out = DigestKey::from_proto(
        local_resp.result.unwrap().output_files[0]
            .digest
            .as_ref()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(read_blob(&proxy_ch, &local_out).await, b"offline-ok");
}

/// The digests of `digests` that the server says it lacks.
async fn missing(ch: &Channel, digests: &[&DigestKey]) -> Vec<DigestKey> {
    re::content_addressable_storage_client::ContentAddressableStorageClient::new(ch.clone())
        .find_missing_blobs(re::FindMissingBlobsRequest {
            instance_name: "main".to_owned(),
            blob_digests: digests.iter().map(|digest| digest.to_proto()).collect(),
            digest_function: re::digest_function::Value::Sha256 as i32,
        })
        .await
        .unwrap()
        .into_inner()
        .missing_blob_digests
        .iter()
        .map(|digest| DigestKey::from_proto(digest).unwrap())
        .collect()
}

/// Buck2 leaves an action's outputs where the action ran and asks about
/// them when another action needs them; told one is missing, it can't
/// upload it and gives the build up. So what upstream made and still holds
/// isn't missing, whether it came from running the action or from its cache.
#[tokio::test]
async fn proxy_reports_upstream_outputs_missing_only_once_upstream_lost_them() {
    let upstream_dir = tempfile::tempdir().unwrap();
    let upstream = TestServer::start(
        upstream_dir.path(),
        "linux-sim",
        64 * 1024 * 1024,
        RemoteBacking::None,
        None,
    )
    .await;
    let script = "import os; os.makedirs('dir/sub'); \
                  open('file', 'w').write('a file'); \
                  open('dir/sub/nested', 'w').write('a nested file')";
    for cached in [false, true] {
        let proxy_dir = tempfile::tempdir().unwrap();
        let up_client = UpstreamClient::connect_lazy(
            &format!("http://{}", upstream.addr),
            "main".to_owned(),
            "linux-sim".to_owned(),
            16,
        )
        .unwrap();
        let proxy = TestServer::start(
            proxy_dir.path(),
            host_os_family(),
            64 * 1024 * 1024,
            RemoteBacking::Upstream(up_client),
            None,
        )
        .await;
        let ch = proxy.channel().await;
        let action = build_and_upload_action(
            &ch,
            "linux-sim",
            vec![python_bin(), "-c".to_owned(), script.to_owned()],
            vec![],
            vec!["file".to_owned(), "dir".to_owned()],
            b"outputs",
        )
        .await;
        let response = execute_action(&ch, &action, false).await.unwrap();
        assert_eq!(response.cached_result, cached);
        assert_eq!(response.result.unwrap().exit_code, 0);

        let (file, nested) = (hash_bytes(b"a file"), hash_bytes(b"a nested file"));
        assert!(!proxy.backend.cas.contains(&file), "still only upstream");
        assert_eq!(missing(&ch, &[&file, &nested]).await, []);
        // Nobody promised this one, so its owner is asked to upload it.
        let source = upload_blob(&upstream.channel().await, b"a source").await;
        assert_eq!(missing(&ch, &[&source]).await, [source]);

        if cached {
            upstream.backend.cas.remove(&nested.hash);
            assert_eq!(missing(&ch, &[&file, &nested]).await, [nested]);
        }
    }
}

#[tokio::test]
async fn ci_mode_s3_zstd_round_trip_and_runtime_env_file_passthrough() {
    let mock_s3 = MockS3::start().await;
    let dir1 = tempfile::tempdir().unwrap();
    let dir2 = tempfile::tempdir().unwrap();
    let env_file = dir1.path().join("runtime-env");
    std::fs::write(&env_file, "AMUX_SIMULATOR_UDID=SIM-AAA-111\n").unwrap();

    let ci1 = TestServer::start(
        dir1.path(),
        host_os_family(),
        64 * 1024 * 1024,
        RemoteBacking::S3(mock_s3.store()),
        Some(env_file.clone()),
    )
    .await;
    let ch1 = ci1.channel().await;
    let py = python_bin();

    // Run action reading dynamic runtime env var.
    let act1 = build_and_upload_action(
        &ch1,
        host_os_family(),
        vec![
            py.clone(),
            "-c".to_owned(),
            "import os; open('udid.txt', 'w').write(os.environ.get('AMUX_SIMULATOR_UDID', ''))"
                .to_owned(),
        ],
        vec![],
        vec!["udid.txt".to_owned()],
        b"env-1",
    )
    .await;
    let r1 = execute_action(&ch1, &act1, false).await.unwrap();
    let d1 =
        DigestKey::from_proto(r1.result.unwrap().output_files[0].digest.as_ref().unwrap()).unwrap();
    assert_eq!(read_blob(&ch1, &d1).await, b"SIM-AAA-111");

    // Update runtime env file WITHOUT restarting ci1 and run another action.
    std::fs::write(&env_file, r#"{"AMUX_SIMULATOR_UDID": "SIM-BBB-222"}"#).unwrap();
    let act2 = build_and_upload_action(
        &ch1,
        host_os_family(),
        vec![
            py,
            "-c".to_owned(),
            "import os; open('udid.txt', 'w').write(os.environ.get('AMUX_SIMULATOR_UDID', ''))"
                .to_owned(),
        ],
        vec![],
        vec!["udid.txt".to_owned()],
        b"env-2",
    )
    .await;
    let r2 = execute_action(&ch1, &act2, false).await.unwrap();
    let d2 =
        DigestKey::from_proto(r2.result.unwrap().output_files[0].digest.as_ref().unwrap()).unwrap();
    assert_eq!(read_blob(&ch1, &d2).await, b"SIM-BBB-222");

    // Verify SigV4 authorization headers were sent and objects in S3 are zstd-compressed.
    assert!(
        mock_s3
            .seen_auth_headers
            .lock()
            .unwrap()
            .iter()
            .all(|h| h.starts_with("AWS4-HMAC-SHA256 "))
    );
    let stored_blob = mock_s3
        .objects
        .lock()
        .unwrap()
        .get(&format!("amux-ci/cas/{}", d1.hash))
        .cloned()
        .expect("output blob must be uploaded to S3");
    assert_eq!(
        &stored_blob[..4],
        &[0x28, 0xB5, 0x2F, 0xFD],
        "S3 blob must be zstd-compressed"
    );

    // Start a completely fresh cold CI daemon backed by the same S3 bucket ->
    // act1 MUST be a 100% cache hit and its output fetched from S3!
    let ci2 = TestServer::start(
        dir2.path(),
        host_os_family(),
        64 * 1024 * 1024,
        RemoteBacking::S3(mock_s3.store()),
        None,
    )
    .await;
    let ch2 = ci2.channel().await;
    let r_hit = execute_action(&ch2, &act1, false).await.unwrap();
    assert!(r_hit.cached_result, "cold CI runner must hit S3 AC");
    assert_eq!(read_blob(&ch2, &d1).await, b"SIM-AAA-111");
}

#[tokio::test]
async fn push_s3_uploads_cas_before_ac_and_warms_cold_ci_runner() {
    let mock_s3 = MockS3::start().await;
    let nova_dir = tempfile::tempdir().unwrap();
    let win_ci_dir = tempfile::tempdir().unwrap();

    // 1. Nova runs a cross-compile action locally (never reads S3).
    let t0 = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        .saturating_sub(1);

    let nova = TestServer::start(
        nova_dir.path(),
        host_os_family(),
        64 * 1024 * 1024,
        RemoteBacking::None,
        None,
    )
    .await;
    let nova_ch = nova.channel().await;
    let py = python_bin();

    let build_action = build_and_upload_action(
        &nova_ch,
        host_os_family(),
        vec![
            py,
            "-c".to_owned(),
            "import os; os.makedirs('bundle', exist_ok=True); open('app.exe', 'wb').write(b'MZ-fake-windows-binary'); open('bundle/helper.dll', 'wb').write(b'DLL-bytes')".to_owned(),
        ],
        vec![],
        vec!["app.exe".to_owned(), "bundle".to_owned()],
        b"win-build-1",
    )
    .await;
    let built = execute_action(&nova_ch, &build_action, false)
        .await
        .unwrap();
    let built_res = built.result.unwrap();
    assert_eq!(built_res.exit_code, 0);
    let exe_digest =
        DigestKey::from_proto(built_res.output_files[0].digest.as_ref().unwrap()).unwrap();

    // 2. One-way `push-s3 --since t0` from nova's data_dir to mock S3, over
    //    what an earlier run of the same action left there.
    mock_s3.objects.lock().unwrap().insert(
        format!("amux-ci/ac/{}", build_action.hash),
        Bytes::from_static(b"an earlier run's result"),
    );
    let stats = push_to_s3(
        nova_dir.path().to_path_buf(),
        PushFilter::SinceEpoch(t0),
        mock_s3.store(),
    )
    .await
    .unwrap();
    assert_eq!(stats.ac_uploaded, 1);
    assert!(stats.cas_uploaded >= 3, "exe + tree + dll blobs uploaded");

    // Verify strict completeness ordering: every CAS PUT happened BEFORE the AC PUT!
    let order = mock_s3.put_order.lock().unwrap().clone();
    let ac_pos = order
        .iter()
        .position(|p| p.starts_with("amux-ci/ac/"))
        .expect("AC must be uploaded");
    let last_cas_pos = order
        .iter()
        .rposition(|p| p.starts_with("amux-ci/cas/"))
        .expect("CAS blobs must be uploaded");
    assert!(
        last_cas_pos < ac_pos,
        "all CAS blobs must be uploaded before AC entry (order: {order:?})"
    );

    // 3. Cold Windows CI runner with a DIFFERENT OSFamily ("windows-only")
    //    cannot execute the build action itself, so it MUST hit S3 AC with 0 compiles!
    let win_ci = TestServer::start(
        win_ci_dir.path(),
        "windows-only",
        64 * 1024 * 1024,
        RemoteBacking::S3(mock_s3.store()),
        None,
    )
    .await;
    let win_ch = win_ci.channel().await;

    let hit = execute_action(&win_ch, &build_action, false).await.unwrap();
    assert!(
        hit.cached_result,
        "cold Windows CI must get AC hit from nova push-s3"
    );
    assert_eq!(
        read_blob(&win_ch, &exe_digest).await,
        b"MZ-fake-windows-binary"
    );
}

#[tokio::test]
async fn nonzero_exit_not_cached_and_timeout_kills_process_tree() {
    let dir = tempfile::tempdir().unwrap();
    let server = TestServer::start(
        dir.path(),
        host_os_family(),
        64 * 1024 * 1024,
        RemoteBacking::None,
        None,
    )
    .await;
    let ch = server.channel().await;
    let py = python_bin();

    // Non-zero exit code must NOT be cached.
    let failing = build_and_upload_action(
        &ch,
        host_os_family(),
        vec![
            py.clone(),
            "-c".to_owned(),
            "import sys; sys.stderr.write('boom'); sys.exit(7)".to_owned(),
        ],
        vec![],
        vec![],
        b"fail-1",
    )
    .await;
    let r1 = execute_action(&ch, &failing, false).await.unwrap();
    assert!(!r1.cached_result);
    assert_eq!(r1.result.as_ref().unwrap().exit_code, 7);
    assert_eq!(r1.result.as_ref().unwrap().stderr_raw, b"boom");

    let r2 = execute_action(&ch, &failing, false).await.unwrap();
    assert!(
        !r2.cached_result,
        "failed actions must never be cached in AC"
    );

    // Timeout must kill the process and return DeadlineExceeded in ExecuteResponse.status.
    let cmd = re::Command {
        arguments: vec![
            py,
            "-c".to_owned(),
            "import time; time.sleep(30)".to_owned(),
        ],
        platform: Some(re::Platform {
            properties: vec![re::platform::Property {
                name: "OSFamily".to_owned(),
                value: host_os_family().to_owned(),
            }],
        }),
        ..Default::default()
    };
    let cmd_d = upload_blob(&ch, &cmd.encode_to_vec()).await;
    let empty_dir = upload_blob(&ch, &re::Directory::default().encode_to_vec()).await;
    let slow_act = re::Action {
        command_digest: Some(cmd_d.to_proto()),
        input_root_digest: Some(empty_dir.to_proto()),
        timeout: Some(prost_types::Duration {
            seconds: 1,
            nanos: 0,
        }),
        do_not_cache: false,
        salt: b"timeout-1".to_vec(),
        platform: None,
    };
    let slow_d = upload_blob(&ch, &slow_act.encode_to_vec()).await;
    let slow_resp = execute_action(&ch, &slow_d, false).await.unwrap();
    assert_eq!(
        slow_resp.status.unwrap().code,
        tonic::Code::DeadlineExceeded as i32
    );
}

#[tokio::test]
async fn output_directory_nested_eviction_invalidates_ac_and_preserves_symlinks() {
    let dir = tempfile::tempdir().unwrap();
    let server = TestServer::start(
        dir.path(),
        host_os_family(),
        64 * 1024 * 1024,
        RemoteBacking::None,
        None,
    )
    .await;
    let ch = server.channel().await;
    let py = python_bin();

    let act = build_and_upload_action(
        &ch,
        host_os_family(),
        vec![
            py,
            "-c".to_owned(),
            "import os; os.makedirs('tree/a', exist_ok=True); open('tree/a/deep.txt', 'w').write('deep-payload'); os.symlink('tree/a/deep.txt', 'link_out')".to_owned(),
        ],
        vec![],
        vec!["tree".to_owned(), "link_out".to_owned()],
        b"tree-1",
    )
    .await;
    let r1 = execute_action(&ch, &act, false).await.unwrap();
    let res1 = r1.result.unwrap();
    assert_eq!(res1.exit_code, 0);
    assert_eq!(res1.output_directories.len(), 1);
    assert_eq!(res1.output_symlinks.len(), 1);
    assert_eq!(res1.output_symlinks[0].target, "tree/a/deep.txt");

    // Evict ONLY the nested file inside the OutputDirectory's Tree!
    let deep_digest = hash_bytes(b"deep-payload");
    server.backend.cas.remove(&deep_digest.hash);

    let mut ac_client = re::action_cache_client::ActionCacheClient::new(ch.clone());
    let err = ac_client
        .get_action_result(re::GetActionResultRequest {
            instance_name: "main".to_owned(),
            action_digest: Some(act.to_proto()),
            ..Default::default()
        })
        .await
        .unwrap_err();
    assert_eq!(
        err.code(),
        tonic::Code::NotFound,
        "evicting a nested file inside an OutputDirectory Tree must invalidate AC"
    );
}

#[tokio::test]
async fn whole_worker_cpu_count_serializes_concurrent_actions() {
    let dir = tempfile::tempdir().unwrap();
    let server = TestServer::start(
        dir.path(),
        host_os_family(),
        64 * 1024 * 1024,
        RemoteBacking::None,
        None,
    )
    .await;
    let ch = server.channel().await;
    let py = python_bin();
    let lock_file = dir.path().join("exclusive.marker");
    let script = format!(
        "import os, time; p = {:?}; assert not os.path.exists(p), 'concurrent overlap!'; open(p, 'w').write('held'); time.sleep(0.25); os.remove(p)",
        lock_file.to_string_lossy()
    );

    let mut actions = Vec::new();
    for i in 0..2u8 {
        let cmd = re::Command {
            arguments: vec![py.clone(), "-c".to_owned(), script.clone()],
            platform: Some(re::Platform {
                properties: vec![
                    re::platform::Property {
                        name: "OSFamily".to_owned(),
                        value: host_os_family().to_owned(),
                    },
                    re::platform::Property {
                        name: "cpu_count".to_owned(),
                        value: "2".to_owned(),
                    },
                ],
            }),
            ..Default::default()
        };
        let cmd_d = upload_blob(&ch, &cmd.encode_to_vec()).await;
        let empty_dir = upload_blob(&ch, &re::Directory::default().encode_to_vec()).await;
        let act = re::Action {
            command_digest: Some(cmd_d.to_proto()),
            input_root_digest: Some(empty_dir.to_proto()),
            timeout: Some(prost_types::Duration {
                seconds: 30,
                nanos: 0,
            }),
            do_not_cache: true,
            salt: vec![i],
            platform: None,
        };
        actions.push(upload_blob(&ch, &act.encode_to_vec()).await);
    }

    let (r1, r2) = tokio::join!(
        execute_action(&ch, &actions[0], true),
        execute_action(&ch, &actions[1], true),
    );
    assert_eq!(r1.unwrap().result.unwrap().exit_code, 0);
    assert_eq!(r2.unwrap().result.unwrap().exit_code, 0);
}

#[tokio::test]
async fn push_s3_works_on_read_only_store() {
    let mock_s3 = MockS3::start().await;
    let nova_dir = tempfile::tempdir().unwrap();
    let t0 = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        .saturating_sub(1);

    let nova = TestServer::start(
        nova_dir.path(),
        host_os_family(),
        64 * 1024 * 1024,
        RemoteBacking::None,
        None,
    )
    .await;
    let ch = nova.channel().await;
    let py = python_bin();

    let action = build_and_upload_action(
        &ch,
        host_os_family(),
        vec![
            py,
            "-c".to_owned(),
            "open('ro.txt', 'w').write('readonly-ok')".to_owned(),
        ],
        vec![],
        vec!["ro.txt".to_owned()],
        b"ro-push",
    )
    .await;
    let built = execute_action(&ch, &action, false).await.unwrap();
    assert_eq!(built.result.unwrap().exit_code, 0);
    drop(nova);

    // Make store directories read-only (simulating systemd ReadOnlyPaths=/var/lib/forge/store).
    let root = nova_dir.path().to_path_buf();
    let dirs = vec![root.clone(), root.join("cas"), root.join("ac")];
    for d in &dirs {
        let mut perms = std::fs::metadata(d).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(d, perms).unwrap();
    }
    struct Restore(Vec<std::path::PathBuf>);
    impl Drop for Restore {
        fn drop(&mut self) {
            for d in &self.0 {
                if let Ok(meta) = std::fs::metadata(d) {
                    let mut perms = meta.permissions();
                    #[allow(clippy::permissions_set_readonly_false)]
                    perms.set_readonly(false);
                    let _ = std::fs::set_permissions(d, perms);
                }
            }
        }
    }
    let _restore = Restore(dirs);

    let stats = push_to_s3(
        nova_dir.path().to_path_buf(),
        PushFilter::SinceEpoch(t0),
        mock_s3.store(),
    )
    .await
    .unwrap();
    assert_eq!(stats.ac_uploaded, 1);
    assert!(stats.cas_uploaded >= 1);
}

#[tokio::test]
async fn client_disconnect_cancels_running_action_and_frees_worker() {
    let dir = tempfile::tempdir().unwrap();
    let server = TestServer::start(
        dir.path(),
        host_os_family(),
        64 * 1024 * 1024,
        RemoteBacking::None,
        None,
    )
    .await;
    let ch = server.channel().await;
    let py = python_bin();

    let make_whole_worker_action = |code: &str, salt: &[u8]| {
        let ch = ch.clone();
        let py = py.clone();
        let code = code.to_owned();
        let salt = salt.to_vec();
        async move {
            let cmd = re::Command {
                arguments: vec![py, "-c".to_owned(), code],
                platform: Some(re::Platform {
                    properties: vec![
                        re::platform::Property {
                            name: "OSFamily".to_owned(),
                            value: host_os_family().to_owned(),
                        },
                        re::platform::Property {
                            name: "cpu_count".to_owned(),
                            value: "2".to_owned(),
                        },
                    ],
                }),
                ..Default::default()
            };
            let cmd_d = upload_blob(&ch, &cmd.encode_to_vec()).await;
            let empty_dir = upload_blob(&ch, &re::Directory::default().encode_to_vec()).await;
            let act = re::Action {
                command_digest: Some(cmd_d.to_proto()),
                input_root_digest: Some(empty_dir.to_proto()),
                timeout: Some(prost_types::Duration {
                    seconds: 60,
                    nanos: 0,
                }),
                do_not_cache: true,
                salt,
                platform: None,
            };
            upload_blob(&ch, &act.encode_to_vec()).await
        }
    };

    let slow = make_whole_worker_action("import time; time.sleep(30)", b"cancel-slow").await;
    let fast = make_whole_worker_action("print('ok')", b"cancel-fast").await;

    let mut exec = re::execution_client::ExecutionClient::new(ch.clone());
    let mut stream = exec
        .execute(re::ExecuteRequest {
            instance_name: "main".to_owned(),
            skip_cache_lookup: true,
            action_digest: Some(slow.to_proto()),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_inner();
    // Wait until the action has started executing, then disconnect.
    let first = stream.message().await.unwrap().expect("stage op");
    assert!(!first.done);
    drop(stream);

    // If cancellation killed the slow action and released its 2-core permit,
    // a second 2-core action must finish well before the 30s sleep!
    let res = tokio::time::timeout(Duration::from_secs(10), execute_action(&ch, &fast, true))
        .await
        .expect("second action should not wait for cancelled 30s action")
        .unwrap();
    assert_eq!(res.result.unwrap().exit_code, 0);
}
