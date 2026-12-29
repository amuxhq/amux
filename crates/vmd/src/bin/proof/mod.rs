mod sleeps;

use std::io::Write as _;
use std::time::Instant;

use anyhow::{Context as _, Result, bail};
use tonic::transport::{Channel, Endpoint};
use wire::machine_service_client::MachineServiceClient;
use wire::{
    CreateVirtualMachineRequest, DeleteMachineCopyRequest, DeleteVirtualMachineRequest,
    DescribeMachinesRequest, ListMachinesRequest, MachinePower, MachineSize, RunInMachineRequest,
    SaveMachineCopyRequest, SleepMachinesRequest, StartVirtualMachineRequest,
    StopVirtualMachineRequest,
};

/// Older than every release, so that none of them is kept in its place.
const VERSION: semver::Version = semver::Version::new(0, 0, 0);

pub type Client = MachineServiceClient<Channel>;

#[tokio::main]
pub async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter("vmd=debug")
        .without_time()
        .with_ansi(false)
        .with_writer(std::io::stderr)
        .init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["vmd"] => vmd::serve(VERSION).await,
        ["on", image, memory_gb, disk_gb] => {
            let choices = vmd::Choices {
                amounts: vm_core::Amounts {
                    memory_gb: memory_gb.parse()?,
                    disk_gb: disk_gb.parse()?,
                },
                image: image.into(),
                owner: 0,
                account: "root".into(),
                by_administrator: false,
                amux: std::env::current_exe()?,
                version: VERSION,
                channel: None,
            };
            let changed = vmd::turn_on(&choices, |said| println!("{said}")).await?;
            println!("changed: {changed}");
            Ok(())
        }
        ["mac", root, amux, inside] => {
            let parts = vmd::mac::Parts {
                amux: amux.into(),
                version: VERSION,
                inside: vmd::mac::Inside::File(inside.into()),
                image: None,
            };
            vmd::mac::hold(root.into(), parts, std::sync::Arc::default()).await;
            Ok(())
        }
        ["mac-on", root, image, memory_gb, disk_gb] => {
            let amounts = vm_core::Amounts {
                memory_gb: memory_gb.parse()?,
                disk_gb: disk_gb.parse()?,
            };
            vmd::mac::turn_on(root.as_ref(), amounts, image)
        }
        ["image", folder] => vmd::make_disk(folder.as_ref()),
        ["off"] => vmd::turn_off(),
        ["describe"] => {
            println!(
                "{:#?}",
                client()
                    .describe_machines(DescribeMachinesRequest {})
                    .await?
            );
            Ok(())
        }
        ["list"] => {
            let all = client()
                .list_machines(ListMachinesRequest {})
                .await?
                .into_inner();
            for each in all.machines {
                println!(
                    "{} {:?} {} {}",
                    each.name,
                    each.power(),
                    each.address,
                    each.problem
                );
            }
            println!("copies: {:?}", all.copies);
            Ok(())
        }
        ["create", name, memory_mib] => create(name, memory_mib.parse()?, None).await,
        ["create", name, memory_mib, copy] => create(name, memory_mib.parse()?, Some(copy)).await,
        ["start", name] => start(name).await,
        ["stop", name] => stop(name).await,
        ["sleep-all"] => {
            client().sleep_machines(SleepMachinesRequest {}).await?;
            Ok(())
        }
        ["delete", name] => delete(name).await,
        ["run", name, script] => {
            let started = Instant::now();
            let output = run(name, script).await?;
            println!("{output}[{:.3}s]", started.elapsed().as_secs_f64());
            Ok(())
        }
        ["copy", name, copy] => {
            let (name, copy) = (name.into(), copy.into());
            client()
                .save_machine_copy(SaveMachineCopyRequest { name, copy })
                .await?;
            Ok(())
        }
        ["uncopy", copy] => {
            let copy = copy.into();
            client()
                .delete_machine_copy(DeleteMachineCopyRequest { copy })
                .await?;
            Ok(())
        }
        ["cycles", machines, rounds, memory_mib] => {
            sleeps::cycles(machines.parse()?, rounds.parse()?, memory_mib.parse()?).await
        }
        ["cuts", rounds, memory_mib] => sleeps::cuts(rounds.parse()?, memory_mib.parse()?).await,
        ["gives-back", memory_mib] => sleeps::gives_back(memory_mib.parse()?).await,
        ["fills", memory_mib] => sleeps::fills(memory_mib.parse()?).await,
        ["many", count, memory_mib] => sleeps::many(count.parse()?, memory_mib.parse()?).await,
        _ => bail!("see docs/SANDBOX_SERVERS.md"),
    }
}

/// A connection made afresh for each call, as the service comes and goes.
pub fn client() -> Client {
    let channel = Endpoint::from_static("http://vmd").connect_with_connector_lazy(
        tower::service_fn(|_| async {
            // A Mac's is in the folder its sandboxes are in.
            let socket = std::env::var("VMD_SOCKET");
            tokio::net::UnixStream::connect(socket.as_deref().unwrap_or(vm_core::SOCKET))
                .await
                .map(hyper_util::rt::TokioIo::new)
        }),
    );
    wire::machine_service_client(channel)
}

pub async fn create(name: &str, memory_mib: u32, copy: Option<&str>) -> Result<()> {
    let request = CreateVirtualMachineRequest {
        name: name.into(),
        size: Some(MachineSize {
            cpus: 2,
            memory_mib,
        }),
        copy: copy.map(str::to_owned),
    };
    client().create_virtual_machine(request).await?;
    Ok(())
}

pub async fn start(name: &str) -> Result<()> {
    let all = client()
        .list_machines(ListMachinesRequest {})
        .await?
        .into_inner();
    let machine = all.machines.into_iter().find(|each| each.name == name);
    let size = machine.context("no such machine")?.size;
    let name = name.into();
    client()
        .start_virtual_machine(StartVirtualMachineRequest { name, size })
        .await?;
    Ok(())
}

pub async fn stop(name: &str) -> Result<()> {
    let name = name.into();
    client()
        .stop_virtual_machine(StopVirtualMachineRequest { name })
        .await?;
    Ok(())
}

pub async fn delete(name: &str) -> Result<()> {
    let name = name.into();
    client()
        .delete_virtual_machine(DeleteVirtualMachineRequest { name })
        .await?;
    Ok(())
}

pub async fn run(name: &str, script: &str) -> Result<String> {
    let request = RunInMachineRequest {
        name: name.into(),
        script: script.into(),
        input: Vec::new(),
    };
    let output = client().run_in_machine(request).await?.into_inner();
    std::io::stderr().write_all(&output.stderr)?;
    if output.exit_code != 0 {
        bail!("it answered {}", output.exit_code);
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub async fn power(name: &str) -> Result<MachinePower> {
    let all = client()
        .list_machines(ListMachinesRequest {})
        .await?
        .into_inner();
    let machine = all.machines.into_iter().find(|each| each.name == name);
    Ok(machine.context("no such machine")?.power())
}
