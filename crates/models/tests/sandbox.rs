use models::sandbox::Kind;
use models::{Bounds, SandboxLife, check};

#[test]
#[ignore = "probe"]
fn probe() {
    let of = std::env::var("PROBE").unwrap_or_default();
    let n = |name: &str| -> usize {
        of.split(',')
            .find_map(|part| part.strip_prefix(name)?.strip_prefix('='))
            .map_or(0, |value| value.parse().unwrap())
    };
    let kind = if n("keeps") == 1 {
        Kind::Keeps
    } else {
        Kind::Forgets
    };
    let model = SandboxLife {
        messages: n("messages") as u8,
        types: n("types") as u8,
        deletes: n("deletes") == 1,
        removes: n("removes") == 1,
        offs: n("offs") as u8,
        lost: n("lost") as u8,
        crashes: n("crashes") as u8,
        cuts: n("cuts") as u8,
        limits: n("limits") as u8,
        vanishes: n("vanishes") == 1,
        put_backs: n("putbacks") as u8,
        laters: n("laters") as u8,
        ..SandboxLife::quiet(kind)
    };
    let bounds = match n("depth") {
        0 => Bounds::exhaustive(),
        depth => Bounds::depth(depth),
    };
    let threads = n("threads").max(1);
    let verdict = check(
        &model,
        bounds.threads(threads).at_most(n("most").max(200_000)),
    );
    println!("{of}: {:?}", verdict.measured);
    for judged in &verdict.properties {
        match &judged.outcome {
            models::Outcome::Holds => {}
            models::Outcome::Fails(path) => {
                println!("  FAILS {}\n    {}", judged.sentence, path.actions.join(", "));
                println!("    {}", path.state);
                if n("alone") > 0 && judged.sentence.starts_with("left alone") {
                    let states = model.told_alone(&path.actions);
                    println!("    alone, {} steps:", states.len());
                    for state in states.iter().take(n("alone")) {
                        println!("    {}", format!("{state:?}").replace("\n       ", " | "));
                    }
                }
            }
            other => println!("  {other:?} {}", judged.sentence),
        }
    }
}
