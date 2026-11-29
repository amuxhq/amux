//! The repository an agent works in, as every client marks it: its name,
//! two letters for its tile, and the tint the tile takes. Checkouts of one
//! repository share all three wherever they are — worktrees, and the same
//! repository on another machine — because they share a remote.

#[cfg(feature = "schema")]
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The colours a repository's tile can take, as sRGB `0xRRGGBB`, oldest
/// hue first. They come from one rule, in OKLCH, the space where equal
/// steps look equal:
///
/// - **One lightness, 0.55.** Every client draws a tile in its colour with
///   white letters, in light and dark alike; at 0.55 every hue holds 4.5:1
///   or more under white, and no tile looks lighter or heavier than another.
/// - **No state's hue.** Hues within 15° of a colour a client gives a state
///   are left out: failure's red and the orange of a permission that never
///   asks (22°–51°), done's green (148°–160°) and the person's blue
///   (258°–263°). What is left is three arcs.
/// - **Equal steps.** Each colour is as vivid as sRGB allows at that hue,
///   up to a chroma of 0.16, and the colours sit at the middles of equal
///   lengths of each arc, measured in OKLab, so neighbours differ by the
///   same amount (at least 0.04) rather than the same angle. Each arc gets
///   colours by its length: three, three and six.
///
/// Twelve is as many as one lightness holds before neighbours blur; more
/// would need a second lightness, which brings muddy dark yellows. The test
/// below holds the rule.
pub const REPOSITORY_COLOURS: [u32; 12] = [
    0x92691D, 0x7C741D, 0x617D1D, 0x22827A, 0x217E91, 0x207AA6, 0x6B5EC9, 0x8256BF, 0x944FB0,
    0xA3489D, 0xAF4387, 0xB73F6E,
];

/// How many tints a repository's tile can take.
pub const REPOSITORY_TINTS: u8 = REPOSITORY_COLOURS.len() as u8;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct Repository {
    /// What its checkouts share: the remote, else the folder's path.
    pub key: String,
    /// What a person calls it: the remote's last segment, else the
    /// folder's name. "amux".
    pub name: String,
    /// The first and last letter or digit of the name, lower case: "ax".
    pub mark: String,
    /// Below [`REPOSITORY_TINTS`], the same for every checkout of it.
    pub tint: u8,
    /// The tile's colour, sRGB `0xRRGGBB`: [`REPOSITORY_COLOURS`] at
    /// `tint`, carried so every client draws the same colour from one table.
    pub colour: u32,
}

impl Repository {
    /// From the checkout a folder is in: its remote, else its main clone's
    /// root (or its own), so a worktree and a subfolder mark as the clone
    /// they belong to; outside Git, from `path` itself.
    pub fn of_checkout(checkout: Option<&wire::Checkout>, path: &str) -> Option<Self> {
        match checkout {
            Some(checkout) => Self::of(
                checkout.remote.as_deref(),
                checkout.main.as_deref().unwrap_or(&checkout.root),
            ),
            None => Self::of(None, path),
        }
    }

    /// From the agent's remote, else its folder. None when neither names
    /// anything a tile can show.
    pub fn of(remote: Option<&str>, cwd: &str) -> Option<Self> {
        let key = match remote {
            Some(remote) if !remote.is_empty() => remote,
            _ => cwd.trim_end_matches(['/', '\\']),
        };
        let name = key.rsplit(['/', '\\']).next().unwrap_or(key).to_owned();
        let letters: Vec<char> = name.chars().filter(|c| c.is_alphanumeric()).collect();
        let mark: String = match letters.as_slice() {
            [] => return None,
            [only] => only.to_lowercase().collect(),
            [first, .., last] => first.to_lowercase().chain(last.to_lowercase()).collect(),
        };
        let tint = tint(key);
        Some(Self {
            key: key.to_owned(),
            name,
            mark,
            tint,
            colour: REPOSITORY_COLOURS[usize::from(tint)],
        })
    }
}

/// FNV-1a over the key, mixed with MurmurHash3's finaliser so the low bits
/// spread: stable across builds and platforms, unlike the standard hasher.
fn tint(key: &str) -> u8 {
    let mut hash = key.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    });
    hash ^= hash >> 16;
    hash = hash.wrapping_mul(0x85eb_ca6b);
    hash ^= hash >> 13;
    hash = hash.wrapping_mul(0xc2b2_ae35);
    hash ^= hash >> 16;
    (hash % u32::from(REPOSITORY_TINTS)) as u8
}

#[cfg(test)]
mod tests {
    use super::{REPOSITORY_COLOURS, Repository};

    /// sRGB `0xRRGGBB` as linear light.
    fn linear(colour: u32) -> [f64; 3] {
        [16, 8, 0].map(|shift| {
            let c = f64::from((colour >> shift) & 0xff) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        })
    }

    /// OKLab's lightness, a and b.
    fn oklab(colour: u32) -> [f64; 3] {
        let [r, g, b] = linear(colour);
        let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
        let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
        let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
        [
            0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s,
            1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s,
            0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s,
        ]
    }

    /// The colours hold the rule their table states.
    #[test]
    fn the_tile_colours_follow_their_rule() {
        let states = [(22.0, 51.0), (148.0, 160.0), (258.0, 263.0)];
        let labs = REPOSITORY_COLOURS.map(oklab);
        for (colour, [lightness, a, b]) in REPOSITORY_COLOURS.iter().zip(labs) {
            assert!(
                (lightness - 0.55).abs() < 0.006,
                "{colour:06X} is at lightness {lightness:.3}"
            );
            let [r, g, bl] = linear(*colour);
            let contrast = 1.05 / (0.2126 * r + 0.7152 * g + 0.0722 * bl + 0.05);
            assert!(
                contrast >= 4.5,
                "{colour:06X} holds {contrast:.2}:1 under white"
            );
            let hue = b.atan2(a).to_degrees().rem_euclid(360.0);
            for (from, to) in states {
                let near = hue > from - 15.0 && hue < to + 15.0;
                assert!(!near, "{colour:06X} at {hue:.0}° is a state's hue");
            }
        }
        // Round the wheel in hue order, each against the next: none blur.
        for (index, here) in labs.iter().enumerate() {
            let next = labs[(index + 1) % labs.len()];
            let apart = here
                .iter()
                .zip(next)
                .map(|(x, y)| (x - y).powi(2))
                .sum::<f64>()
                .sqrt();
            assert!(
                apart >= 0.038,
                "colours {index} and the next are {apart:.3} apart"
            );
        }
    }

    #[test]
    fn a_remote_names_the_repository_wherever_it_is_checked_out() {
        let main = Repository::of(Some("github.com/amuxhq/amux"), "/Users/ada/src/amux").unwrap();
        let worktree = Repository::of(
            Some("github.com/amuxhq/amux"),
            "/Users/ada/.wt/trees/amux/macgui",
        )
        .unwrap();
        assert_eq!(main, worktree);
        assert_eq!(main.name, "amux");
        assert_eq!(main.mark, "ax");
    }

    #[test]
    fn without_a_remote_the_folder_names_it() {
        let local = Repository::of(None, "/Users/ada/notes/").unwrap();
        assert_eq!((local.name.as_str(), local.mark.as_str()), ("notes", "ns"));
        assert_eq!(Repository::of(None, "/x").unwrap().mark, "x");
        assert_eq!(Repository::of(None, "/").map(|r| r.mark), None);
        assert_eq!(Repository::of(None, "C:\\src\\Amux-2").unwrap().mark, "a2");
    }

    #[test]
    fn the_tint_is_fixed_for_a_key() {
        // Clients store nothing about tints: a change here recolours every
        // repository everywhere, so the values are pinned.
        let tints: Vec<u8> = ["amux", "website", "notes", "skills", "amuxcloud", "wt"]
            .iter()
            .map(|name| super::tint(&format!("github.com/amuxhq/{name}")))
            .collect();
        assert_eq!(tints, [9, 11, 10, 11, 8, 1]);
    }

    #[test]
    fn the_colour_is_the_tints() {
        let amux = Repository::of(Some("github.com/amuxhq/amux"), "/src/amux").unwrap();
        assert_eq!(
            amux.colour,
            super::REPOSITORY_COLOURS[usize::from(amux.tint)]
        );
    }
}
