use wire::{BasicAuth, HttpHeader};

use super::*;

fn secret(placeholder: &str) -> WantedSecret {
    WantedSecret {
        placeholder: placeholder.to_owned(),
        name: "Hetzner".to_owned(),
        ..WantedSecret::default()
    }
}

fn get(url: &str) -> UseWebsite {
    UseWebsite {
        method: "get".to_owned(),
        url: url.to_owned(),
        headers: vec![HttpHeader {
            name: "Authorization".to_owned(),
            value: "Bearer {{key}}".to_owned(),
        }],
        ..UseWebsite::default()
    }
}

fn takes(asked: UseWebsite) -> Result<UseWebsite, Unusable> {
    website(asked, &[secret("key")], "To look")
}

#[test]
fn a_request_is_shown_as_it_will_be_made() {
    let asked = takes(get(
        "https://API.Hetzner.cloud:443/v1/../v1/servers?a=b c#top",
    ))
    .unwrap();
    assert_eq!(asked.host, "api.hetzner.cloud");
    assert_eq!(asked.url, "https://api.hetzner.cloud/v1/servers?a=b%20c");
    assert_eq!(asked.method, "GET");
    assert_eq!(asked.effect(), RequestEffect::Reads);
}

#[test]
fn what_a_request_does_follows_from_its_method_and_body() {
    let site = "a.example".to_owned();
    let is = |method: &str, body: &str, header: Option<&str>| {
        let mut asked = get("https://a.example/graphql");
        asked.method = method.to_owned();
        asked.body = body.to_owned();
        asked.headers.extend(header.map(|name| HttpHeader {
            name: name.to_owned(),
            value: "DELETE".to_owned(),
        }));
        need(&takes(asked).unwrap())
    };
    let url = "https://a.example/graphql".to_owned();
    let (query, mutation) = (r#"{"query":"{a}"}"#, r#"{"query":"mutation{a}"}"#);
    let changes = |queries| Need::Changes {
        site: site.clone(),
        queries,
    };
    assert_eq!(is("GET", "", None), Need::Reads { site: site.clone() });
    assert_eq!(is("HEAD", "", None), Need::Reads { site: site.clone() });
    assert_eq!(is("GET", "", Some("X-HTTP-Method-Override")), changes(None));
    assert_eq!(is("DELETE", "", None), changes(None));
    assert_eq!(is("PUT", query, None), changes(None));
    assert_eq!(is("POST", "{}", None), changes(None));
    assert_eq!(is("POST", mutation, None), changes(Some(url.clone())));
    assert_eq!(is("POST", query, None), Need::Queries { site, url });
}

/// Another port of a host is somebody else's service as often as not.
#[test]
fn a_website_is_its_host_and_any_unusual_port() {
    let site = |url: &str| need(&takes(get(url)).unwrap());
    let is = |site: &str| Need::Reads {
        site: site.to_owned(),
    };
    assert_eq!(site("https://a.example:443/b"), is("a.example"));
    assert_eq!(site("https://a.example:8443/b"), is("a.example:8443"));
}

#[test]
fn a_request_that_would_let_a_key_out_or_makes_no_sense_is_refused() {
    let refused = |change: &dyn Fn(&mut UseWebsite)| {
        let mut asked = get("https://a.example/b");
        change(&mut asked);
        takes(asked).unwrap_err().to_string()
    };
    let header = |name: &str, value: &str| {
        let (name, value) = (name.to_owned(), value.to_owned());
        move |asked: &mut UseWebsite| {
            asked.headers.push(HttpHeader {
                name: name.clone(),
                value: value.clone(),
            });
        }
    };
    let url = |url: &'static str| move |asked: &mut UseWebsite| asked.url = url.to_owned();
    type Change<'a> = &'a dyn Fn(&mut UseWebsite);
    let all: [(&str, Change); 14] = [
        ("Only https", &url("http://a.example/b")),
        ("whole address", &url("/b")),
        ("sign-in in it", &url("https://me:pass@a.example/b")),
        ("not in the address", &url("https://a.example/{{key}}")),
        (
            "not in the address",
            &url("https://a.example/?token={{key}}"),
        ),
        ("not in the address", &url("https://{{key}}.example/")),
        ("not in the address or the body", &|asked| {
            asked.body = "{{key}}".to_owned()
        }),
        ("amux sets it", &header("Host", "b.example")),
        ("amux sets it", &header("accept-encoding", "gzip")),
        ("isn't one of secrets", &header("X-Key", "{{other}}")),
        ("can't be sent", &header("X-Key", "a\r\nHost: b.example")),
        ("isn't a header's name", &header("X Key", "a")),
        ("not both", &|asked| {
            asked.basic = Some(BasicAuth::default())
        }),
        ("too long", &|asked| asked.body = "a".repeat(LONGEST)),
    ];
    for (why, change) in all {
        let said = refused(change);
        // A host with braces in it is no address at all.
        assert!(
            said.contains(why) || said.contains("whole address"),
            "{why}: {said}"
        );
    }
    let unused = website(
        get("https://a.example"),
        &[secret("key"), secret("b")],
        "To look",
    );
    assert!(unused.unwrap_err().to_string().ends_with("Not placed: b"));
    let none = website(get("https://a.example"), &[], "To look");
    assert!(none.unwrap_err().to_string().contains("at least one"));
}

#[test]
fn keys_go_where_their_placeholders_are_and_are_hidden_from_what_comes_back() {
    let mut asked = get("https://a.example");
    asked.headers = vec![HttpHeader {
        name: "X-Key".to_owned(),
        value: "a={{ app }}; k={{key}}".to_owned(),
    }];
    asked.basic = Some(BasicAuth {
        username: "me".to_owned(),
        password: "{{key}}".to_owned(),
    });
    let asked = website(asked, &[secret("key"), secret("app")], "To look").unwrap();
    let key = |text: &str| Key::new(text.as_bytes()).unwrap();
    let keys = BTreeMap::from([
        ("key".to_owned(), key("{{app}}")),
        ("app".to_owned(), key("s3cret")),
    ]);
    let filled = fill(&asked, &keys).ok().unwrap();
    let sent: Vec<_> = filled
        .headers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    // A key that looks like a placeholder is still only a key.
    let basic = "bWU6e3thcHB9fQ==";
    assert_eq!(
        sent,
        [
            ("X-Key", "a=s3cret; k={{app}}"),
            ("Authorization", &format!("Basic {basic}")),
        ]
    );
    let back = format!(r#"{{"auth":"{basic}","key":"s3cret"}}"#);
    let shown = filled.hidden.hide(back.as_bytes(), false);
    assert_eq!(
        String::from_utf8(shown).unwrap(),
        r#"{"auth":"••••","key":"••••"}"#
    );

    let broken = BTreeMap::from([
        ("key".to_owned(), key("a\nb")),
        ("app".to_owned(), key("c")),
    ]);
    assert!(fill(&asked, &broken).is_err());
}
