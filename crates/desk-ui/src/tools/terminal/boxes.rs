//! Frames, blocks and the separators of prompts, drawn as shapes that fill
//! their cell: beside and under one another they meet at any size, which the
//! letters of a font never quite do.
//!
//! A line is about an eighth of a cell wide and a heavy one twice that; a
//! double one is two light ones a light one apart. All of it is worked out
//! in pixels, so that lines are as thick in one cell as in the next.

use std::collections::HashMap;
use std::fmt::Write as _;

use gui::brush::Brush;
use gui::color::Shade;
use gui::geom::{Rect, rect};
use gui::sketch::{Drawn, Line, Sketch};

/// Whether a character is drawn here rather than by a font.
pub fn is_box(sign: char) -> bool {
    matches!(sign, '\u{2500}'..='\u{259F}' | '\u{E0B0}'..='\u{E0B7}')
}

/// Whether it is a patch of colour rather than something read.
pub fn is_patch(sign: char) -> bool {
    matches!(sign, '\u{2580}'..='\u{259F}' | '\u{E0B0}'..='\u{E0B7}')
}

/// Whether many in a row are one, only wider.
pub fn runs_on(sign: char) -> bool {
    matches!(
        sign,
        '\u{2500}' | '\u{2501}' | '\u{2550}' | '\u{2580}'..='\u{2588}' | '\u{2591}'..='\u{2594}'
    )
}

/// The curved and slanted ones, as last drawn: by what they are, their size
/// in pixels and their colour.
#[derive(Default)]
pub struct Curves(HashMap<(char, u32, u32, Shade), Drawn>);

impl Curves {
    /// Lets go of what is of no use at another size.
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// Draws one in its cell, which is given in pixels as is how wide a light
/// line is.
pub fn draw(
    brush: &mut Brush,
    cell: Rect,
    (scale, light): (f32, f32),
    sign: char,
    ink: Shade,
    curves: &mut Curves,
) {
    let to_points = 1.0 / scale;
    let path = match sign {
        '\u{256D}'..='\u{2570}' => arc(sign, cell, light),
        '\u{2571}'..='\u{2573}' => slants(sign, cell),
        '\u{E0B0}'..='\u{E0B7}' => separator(sign, cell),
        _ => {
            let (parts, strength) = fills(sign, cell, light);
            let ink = if strength < 1.0 {
                ink.faded(strength)
            } else {
                ink
            };
            for part in parts {
                brush.fill(part * to_points, [0.0; 4], ink);
            }
            return;
        }
    };
    let key = (sign, cell.width as u32, cell.height as u32, ink);
    let drawn = curves.0.entry(key).or_default();
    let mut sketch = Sketch::default();
    // The path is in pixels from the cell's corner, and a sketch in points.
    let path = path.points(to_points);
    match matches!(sign, '\u{E0B0}' | '\u{E0B2}' | '\u{E0B4}' | '\u{E0B6}') {
        true => sketch.fill(path, ink),
        false => sketch.stroke(path, ink, Line::wide(light * to_points)),
    }
    brush.sketch(cell * to_points, sketch, drawn);
}

/// A path by its steps, each a letter with the places it takes.
struct Path(Vec<(char, Vec<(f32, f32)>)>);

impl Path {
    fn points(&self, by: f32) -> String {
        let mut said = String::new();
        for (step, places) in &self.0 {
            said.push(*step);
            for (x, y) in places {
                let _ = write!(said, "{} {} ", x * by, y * by);
            }
        }
        said
    }
}

/// A cell's middle, where a line as thick as this has its edges on pixels.
fn middle(cell: Rect, light: f32) -> (f32, f32) {
    let snap = |at: f32| match light as u32 % 2 {
        1 => at.floor() + 0.5,
        _ => at.floor(),
    };
    (
        snap(cell.x + cell.width / 2.0),
        snap(cell.y + cell.height / 2.0),
    )
}

/// ╭ goes down and right, ╮ down and left, ╯ up and left, ╰ up and right.
fn arc(sign: char, cell: Rect, light: f32) -> Path {
    let (x, y) = middle(cell, light);
    let (x, y) = (x - cell.x, y - cell.y);
    let (down, right) = (matches!(sign, '╭' | '╮'), matches!(sign, '╭' | '╰'));
    let radius = cell.width.min(cell.height) / 2.0;
    let (end_y, turn_y) = if down {
        (cell.height, y + radius)
    } else {
        (0.0, y - radius)
    };
    let (end_x, turn_x) = if right {
        (cell.width, x + radius)
    } else {
        (0.0, x - radius)
    };
    // How far towards the corner the handles of a quarter circle reach.
    let reach = 1.0 - 0.5523;
    let near = |turn: f32, at: f32| at + (turn - at) * reach;
    Path(vec![
        ('M', vec![(x, end_y)]),
        ('L', vec![(x, turn_y)]),
        (
            'C',
            vec![(x, near(turn_y, y)), (near(turn_x, x), y), (turn_x, y)],
        ),
        ('L', vec![(end_x, y)]),
    ])
}

fn slants(sign: char, cell: Rect) -> Path {
    let (wide, tall) = (cell.width, cell.height);
    let mut steps = Vec::new();
    if sign != '╲' {
        steps.extend([('M', vec![(wide, 0.0)]), ('L', vec![(0.0, tall)])]);
    }
    if sign != '╱' {
        steps.extend([('M', vec![(0.0, 0.0)]), ('L', vec![(wide, tall)])]);
    }
    Path(steps)
}

/// The arrows and half rounds between the parts of a prompt. The even ones
/// are filled, and the odd ones outlined.
fn separator(sign: char, cell: Rect) -> Path {
    let (wide, tall) = (cell.width, cell.height);
    // Which edge it stands on, and which it points to.
    let (from, to) = match sign {
        '\u{E0B0}' | '\u{E0B1}' | '\u{E0B4}' | '\u{E0B5}' => (0.0, wide),
        _ => (wide, 0.0),
    };
    let start = ('M', vec![(from, 0.0)]);
    let steps = match sign {
        '\u{E0B0}'..='\u{E0B3}' => vec![
            start,
            ('L', vec![(to, tall / 2.0)]),
            ('L', vec![(from, tall)]),
        ],
        _ => {
            let past = to + (to - from) * 0.33;
            vec![start, ('C', vec![(past, 0.0), (past, tall), (from, tall)])]
        }
    };
    Path(steps)
}

/// The boxes of one that is made of them, and how strong they are.
fn fills(sign: char, cell: Rect, light: f32) -> (Vec<Rect>, f32) {
    let part = |x: f32, y: f32, wide: f32, tall: f32| {
        rect(
            cell.x + cell.width * x,
            cell.y + cell.height * y,
            cell.width * wide,
            cell.height * tall,
        )
    };
    let code = sign as u32;
    let whole = |of| (vec![of], 1.0);
    match sign {
        '\u{2580}' => whole(part(0.0, 0.0, 1.0, 0.5)),
        '\u{2581}'..='\u{2588}' => {
            let eighths = (code - 0x2580) as f32 / 8.0;
            whole(part(0.0, 1.0 - eighths, 1.0, eighths))
        }
        '\u{2589}'..='\u{258F}' => whole(part(0.0, 0.0, (0x2590 - code) as f32 / 8.0, 1.0)),
        '\u{2590}' => whole(part(0.5, 0.0, 0.5, 1.0)),
        '\u{2591}'..='\u{2593}' => (vec![part(0.0, 0.0, 1.0, 1.0)], (code - 0x2590) as f32 / 4.0),
        '\u{2594}' => whole(part(0.0, 0.0, 1.0, 0.125)),
        '\u{2595}' => whole(part(0.875, 0.0, 0.125, 1.0)),
        '\u{2596}'..='\u{259F}' => {
            // Upper left, upper right, lower left, lower right.
            const QUARTERS: [&str; 10] = [
                "  x ", "   x", "x   ", "x xx", "x  x", "xxx ", "xx x", " x  ", " xx ", " xxx",
            ];
            let on = QUARTERS[(code - 0x2596) as usize].bytes().enumerate();
            let on = on.filter(|(_, it)| *it == b'x');
            let halves = on.map(|(at, _)| {
                let (x, y) = ((at % 2) as f32 / 2.0, (at / 2) as f32 / 2.0);
                part(x, y, 0.5, 0.5)
            });
            (halves.collect(), 1.0)
        }
        '\u{2504}'..='\u{250B}' | '\u{254C}'..='\u{254F}' => (dashes(code, cell, light), 1.0),
        _ => (arms(sign, cell, light), 1.0),
    }
}

fn dashes(code: u32, cell: Rect, light: f32) -> Vec<Rect> {
    let two = code >= 0x254C;
    let at = if two { code - 0x254C } else { code - 0x2504 };
    let count = match (two, at) {
        (true, _) => 2,
        (_, 0..4) => 3,
        _ => 4,
    };
    let down = if two { at >= 2 } else { at % 4 >= 2 };
    let wide = if at % 2 == 1 { light * 2.0 } else { light };
    let (x, y) = middle(cell, wide);
    let step = if down { cell.height } else { cell.width } / count as f32;
    let gap = (step * 0.3).round().max(1.0);
    let dashes = (0..count).map(|at| {
        let edge = |at: i32| (at as f32 * step).round();
        let (from, long) = (edge(at), edge(at + 1) - edge(at) - gap);
        match down {
            true => rect(x - wide / 2.0, cell.y + from, wide, long),
            false => rect(cell.x + from, y - wide / 2.0, long, wide),
        }
    });
    dashes.collect()
}

/// Each one's arms up, right, down and left: 0 for none, 1 light, 2 heavy
/// and 3 double.
const ARMS: [(u32, &str); 16] = [
    (0x2500, "0101 0202 1010 2020"),
    (0x250C, "0110 0210 0120 0220 0011 0012 0021 0022"),
    (0x2514, "1100 1200 2100 2200 1001 1002 2001 2002"),
    (0x251C, "1110 1210 2110 1120 2120 2210 1220 2220"),
    (0x2524, "1011 1012 2011 1021 2021 2012 1022 2022"),
    (0x252C, "0111 0112 0211 0212 0121 0122 0221 0222"),
    (0x2534, "1101 1102 1201 1202 2101 2102 2201 2202"),
    (0x253C, "1111 1112 1211 1212 2111 1121 2121 2112"),
    (0x2544, "2211 1122 1221 2212 1222 2122 2221 2222"),
    (0x2550, "0303 3030 0310 0130 0330 0013 0031 0033"),
    (0x2558, "1300 3100 3300 1003 3001 3003"),
    (0x255E, "1310 3130 3330 1013 3031 3033"),
    (0x2564, "0313 0131 0333 1303 3101 3303"),
    (0x256A, "1313 3131 3333"),
    (0x2574, "0001 1000 0100 0010 0002 2000 0200 0020"),
    (0x257C, "0201 1020 0102 2010"),
];

fn arms_of(sign: char) -> Option<[u8; 4]> {
    let code = sign as u32;
    let (from, all) = ARMS.iter().rev().find(|(from, _)| *from <= code)?;
    let one = all.split(' ').nth((code - from) as usize)?.as_bytes();
    Some([0, 1, 2, 3].map(|at| one[at] - b'0'))
}

fn arms(sign: char, cell: Rect, light: f32) -> Vec<Rect> {
    let Some([up, right, down, left]) = arms_of(sign) else {
        return Vec::new();
    };
    let (x, y) = middle(cell, light);
    let half = light / 2.0;
    let thick = |arm: u8| if arm == 2 { light * 2.0 } else { light };
    // How far past the middle one arm goes, to cover those across it.
    let reach = |one: u8, other: u8| {
        let far = |arm: u8| match arm {
            0 => 0.0,
            3 => light + half,
            arm => thick(arm) / 2.0,
        };
        far(one).max(far(other))
    };
    // Where one line of a double arm begins, from the middle along the arm:
    // short of it where an arm leaves on that line's side, and past it where
    // none does, to meet the far line of a double one opposite.
    let start = |side: u8, opposite: u8| match (side, opposite) {
        (3, _) => light - half,
        (0, 3) => -(light + half),
        (0, _) => -half,
        (side, _) => thick(side) / 2.0,
    };
    let mut parts = Vec::new();
    // Along its arm and across it, each from the middle, or for an arm that
    // lies down the other way round.
    let mut put = |lies: bool, along: [f32; 2], across: [f32; 2]| {
        let [from, to] = [along[0].min(along[1]), along[0].max(along[1])];
        let [least, most] = across;
        parts.push(match lies {
            true => rect(from, least, to - from, most - least),
            false => rect(least, from, most - least, to - from),
        });
    };
    let ways = [
        (up, false, -1.0, cell.y, [left, right]),
        (down, false, 1.0, cell.bottom(), [left, right]),
        (left, true, -1.0, cell.x, [up, down]),
        (right, true, 1.0, cell.right(), [up, down]),
    ];
    for (arm, lies, sign, end, [before, after]) in ways {
        let (along, across) = if lies { (x, y) } else { (y, x) };
        match arm {
            0 => {}
            3 => {
                for (at, side, opposite) in [
                    (across - light, before, after),
                    (across + light, after, before),
                ] {
                    let from = along + sign * start(side, opposite);
                    put(lies, [from, end], [at - half, at + half]);
                }
            }
            arm => {
                let wide = thick(arm) / 2.0;
                let from = along - sign * reach(before, after);
                put(lies, [from, end], [across - wide, across + wide]);
            }
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    const CELL: Rect = Rect {
        x: 14.0,
        y: 34.0,
        width: 15.0,
        height: 34.0,
    };

    /// Whether any of its boxes touches this side of the cell.
    fn touches(sign: char) -> [bool; 4] {
        let (parts, _) = fills(sign, CELL, 2.0);
        let any = |meets: &dyn Fn(&Rect) -> bool| parts.iter().any(meets);
        [
            any(&|it| it.y == CELL.y),
            any(&|it| it.right() == CELL.right()),
            any(&|it| it.bottom() == CELL.bottom()),
            any(&|it| it.x == CELL.x),
        ]
    }

    #[test]
    fn a_frame_meets_the_cells_beside_it() {
        assert_eq!(touches('─'), [false, true, false, true]);
        assert_eq!(touches('┌'), [false, true, true, false]);
        assert_eq!(touches('╣'), [true, false, true, true]);
        assert_eq!(touches('┼'), [true; 4]);
        assert_eq!(touches('╹'), [true, false, false, false]);
        for code in 0x2500..=0x257F {
            let sign = char::from_u32(code).unwrap();
            let curved = matches!(code, 0x256D..=0x2573);
            let (parts, _) = fills(sign, CELL, 2.0);
            assert_eq!(parts.is_empty(), curved, "{sign}");
        }
    }

    #[test]
    fn its_lines_have_their_edges_on_whole_pixels() {
        for light in [1.0, 2.0, 3.0] {
            for sign in "┌┤┴╬═║╪".chars() {
                for part in fills(sign, CELL, light).0 {
                    let edges = [part.x, part.y, part.right(), part.bottom()];
                    let whole = edges.iter().all(|edge| edge.fract() == 0.0);
                    assert!(whole, "{sign} at {light}: {part:?}");
                }
            }
        }
    }

    #[test]
    fn quarters_are_where_they_are_named() {
        let corner = |sign| {
            let (parts, _) = fills(sign, CELL, 2.0);
            let parts = parts.iter();
            let mut at: Vec<_> = parts.map(|it| (it.x > CELL.x, it.y > CELL.y)).collect();
            at.sort_unstable();
            at
        };
        assert_eq!(corner('▘'), [(false, false)]);
        assert_eq!(corner('▗'), [(true, true)]);
        assert_eq!(corner('▚'), [(false, false), (true, true)]);
    }
}
