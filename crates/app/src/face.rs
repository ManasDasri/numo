use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
    time::Duration,
};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use numo_core::Look;

struct Shape {
    name: &'static str,
    // Halfway between the eyes, on a square from -100 to 100.
    eyes: (f32, f32),
    // Where it touches the ground.
    foot: f32,
    outline: &'static str,
}

// The first is Numo's own.
#[rustfmt::skip]
const ALL: [Shape; 9] = [
    Shape { name: "Numo", eyes: (0., -10.), foot: 94., outline: "M0 -94C80 -94 94 -80 94 0 94 80 80 94 0 94 -80 94 -94 80 -94 0 -94 -80 -80 -94 0 -94Z" },
    Shape { name: "Circle", eyes: (0., -12.), foot: 96., outline: "M0 -96C53 -96 96 -53 96 0 96 53 53 96 0 96 -53 96 -96 53 -96 0 -96 -53 -53 -96 0 -96Z" },
    Shape { name: "Clover", eyes: (0., -8.), foot: 95., outline: "M0 -80C38 -130 130 -38 80 0 130 38 38 130 0 80 -38 130 -130 38 -80 0 -130 -38 -38 -130 0 -80Z" },
    Shape { name: "Pebble", eyes: (2., 2.), foot: 92., outline: "M14 -90C58 -88 98 -24 97 24 96 72 52 92 0 92 -54 92 -96 74 -96 30 -96 -18 -34 -92 14 -90Z" },
    Shape { name: "Drop", eyes: (0., 18.), foot: 96., outline: "M0 -97C12 -97 22 -88 32 -72 56 -36 84 -4 84 28 84 68 46 96 0 96 -46 96 -84 68 -84 28 -84 -4 -56 -36 -32 -72 -22 -88 -12 -97 0 -97Z" },
    Shape { name: "Star", eyes: (0., -6.), foot: 83., outline: "M0 -96C10 -96 20 -89 26 -81 33 -73 37 -64 43 -60 50 -55 59 -54 69 -50 79 -46 88 -39 91 -30 94 -20 91 -9 85 0 79 9 73 15 70 23 68 30 69 39 69 50 68 61 65 72 56 78 48 84 37 84 26 81 16 78 8 74 0 74 -8 74 -16 78 -26 81 -37 84 -48 84 -56 78 -65 72 -68 61 -69 50 -69 39 -68 30 -70 23 -73 15 -79 9 -85 0 -91 -9 -94 -20 -91 -30 -88 -39 -79 -46 -69 -50 -59 -54 -50 -55 -43 -60 -37 -64 -33 -73 -26 -81 -20 -89 -10 -96 0 -96Z" },
    Shape { name: "Tall", eyes: (0., -26.), foot: 97., outline: "M0 -97C56 -97 72 -76 72 0 72 76 56 97 0 97 -56 97 -72 76 -72 0 -72 -76 -56 -97 0 -97Z" },
    Shape { name: "Dome", eyes: (0., 4.), foot: 80., outline: "M-96 38C-96 -36 -54 -80 0 -80 54 -80 96 -36 96 38 96 66 82 80 54 80 54 80 -54 80 -54 80 -82 80 -96 66 -96 38Z" },
    Shape { name: "Wide", eyes: (0., -8.), foot: 74., outline: "M0 -74C70 -74 97 -62 97 0 97 62 70 74 0 74 -70 74 -97 62 -97 0 -97 -62 -70 -74 0 -74Z" },
];
pub const SHAPES: u8 = ALL.len() as u8;

// The first is black in light mode and white in dark mode.
const PAINTS: [(&str, u32); 10] = [
    ("Black or white", 0),
    ("Blue", 0x2E6BFF),
    ("Violet", 0x7A4DFF),
    ("Pink", 0xE14FBF),
    ("Red", 0xF7504A),
    ("Orange", 0xFF8126),
    ("Yellow", 0xE9A100),
    ("Green", 0x2BAF59),
    ("Teal", 0x0FA8A0),
    ("Brown", 0x9A6A4A),
];
pub const COLORS: u8 = PAINTS.len() as u8;

// Shadow drawings by dots across and down.
type Shadows = HashMap<(usize, usize), &'static [u8]>;

// A name to keep it under, and its SVG.
type Drawing = (SharedString, Vec<u8>);

const HOP: Duration = Duration::from_millis(600);
// Still bots this big stand on a shadow. Smaller ones only get one while they hop.
const GROUNDED: f32 = 64.;

// The order in which a 4 by 4 patch of dots fills in, for dithering.
pub const BAYER: [[f32; 4]; 4] =
    [[0., 8., 2., 10.], [12., 4., 14., 6.], [3., 11., 1., 9.], [15., 7., 13., 5.]];

// Each shape's body and eyes, as drawings GPUI can keep and tint. Free-form paths cost far more memory.
static LAYERS: LazyLock<Vec<[Drawing; 2]>> = LazyLock::new(|| {
    let drawing = |name: String, inside: String| {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-100 -100 200 200">{inside}</svg>"#
        );
        (name.into(), svg.into_bytes())
    };
    let layers = ALL.iter().map(|shape| {
        let body = format!(r#"<path d="{}"/>"#, shape.outline);
        [
            drawing(format!("{}-body", shape.name), body),
            drawing(format!("{}-eyes", shape.name), eyes(shape)),
        ]
    });
    layers.collect()
});

fn eyes(shape: &Shape) -> String {
    let (x, y) = shape.eyes;
    let eye = |x: f32| format!(r#"<ellipse cx="{x}" cy="{y}" rx="12" ry="20"/>"#);
    eye(x - 25.) + &eye(x + 25.)
}

#[derive(IntoElement)]
pub struct Face {
    look: Look,
    size: Pixels,
    scale: f32,
    follows: bool,
    hops: bool,
}

pub fn face(look: Look, size: Pixels) -> Face {
    Face { look, size, scale: 1., follows: false, hops: false }
}

pub fn shape_name(shape: u8) -> &'static str {
    ALL[shape as usize % ALL.len()].name
}

pub fn color_name(color: u8) -> &'static str {
    PAINTS[color as usize % PAINTS.len()].0
}

pub fn ink(look: Look, cx: &App) -> Hsla {
    match look.color % COLORS {
        0 => cx.theme().foreground,
        color => rgb(PAINTS[color as usize].1).into(),
    }
}

impl Face {
    fn shadow(&self, shape: &Shape, color: Hsla) -> Svg {
        static DRAWN: LazyLock<Mutex<Shadows>> = LazyLock::new(Default::default);
        let side = f32::from(self.size);
        // Finer dots on small bots, so a few still read as a shadow.
        let dot = (side / 56.).clamp(1., 2.);
        let across = ((side * 0.76 / dot).round() as usize).max(8);
        let down = ((side * 0.14 / dot).round() as usize).max(4);
        // ponytail: keeps one small drawing per size for good; the app uses a handful of sizes.
        let drawing = *DRAWN
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .entry((across, down))
            .or_insert_with(|| dots(across, down).into_bytes().leak());
        let (wide, tall) = (across as f32 * dot, down as f32 * dot);
        let foot = side * (0.5 + shape.foot / 200.);
        let shadow = svg()
            .data(drawing)
            .absolute()
            .left(px((side - wide) / 2.))
            .top(px(foot - tall / 2. + 1.))
            .w(px(wide))
            .h(px(tall))
            .text_color(color);
        if self.hops { shadow.with_timed_transformation(breathe()) } else { shadow }
    }

    // The window has to redraw when the mouse moves for this to be seen.
    pub fn follow_mouse(mut self) -> Self {
        self.follows = true;
        self
    }

    pub fn hopping(mut self) -> Self {
        self.hops = true;
        self
    }

    // Hops, and lands as another shape each time.
    pub fn shifting(self, id: impl Into<ElementId>) -> AnyElement {
        let others = SHAPES - 1;
        // Two steps a hop, because it lands halfway through.
        let steps = others as usize * 2;
        let shift = Animation::new(HOP * others as u32).with_steps(steps).repeat_synced();
        self.hopping()
            .with_animation(id, shift, move |mut face, time| {
                let step = (time * steps as f32).round() as u8;
                face.look.shape = 1 + step.div_ceil(2) % others;
                face
            })
            .into_any_element()
    }

    pub fn arriving(self, id: impl Into<ElementId>, after: u64) -> AnyElement {
        let whole = 420 + after;
        let pop = move |time: f32| {
            let time = ((time * whole as f32 - after as f32) / 420.).clamp(0., 1.);
            1. - (1. - time).powi(3) * (1. - 1.6 * time)
        };
        let arrive = Animation::new(Duration::from_millis(whole)).with_easing(pop);
        self.with_animation(id, arrive, |mut face, scale| {
            face.scale = scale.max(0.);
            face
        })
        .into_any_element()
    }
}

impl RenderOnce for Face {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let body = ink(self.look, cx);
        let plain = self.look.color.is_multiple_of(COLORS);
        let eyes = if plain { cx.theme().background } else { white() };
        let layers = &LAYERS[self.look.shape as usize % ALL.len()];
        let shape = &ALL[self.look.shape as usize % ALL.len()];
        let spot = div().relative().flex_none().size(self.size);
        let spot = if self.hops || f32::from(self.size) >= GROUNDED {
            spot.child(self.shadow(shape, body.opacity(0.6)))
        } else {
            spot
        };
        if self.hops {
            let hop = hop(self.size);
            let layer = |(_, drawing): &Drawing, color| {
                svg().data(drawing).absolute().size_full().text_color(color)
            };
            return spot.children([
                layer(&layers[0], body).with_timed_transformation(hop),
                layer(&layers[1], eyes).with_timed_transformation(hop),
            ]);
        }
        let paint = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, cx: &mut App| {
            let gaze = if self.follows {
                toward(window.mouse_position() - bounds.center(), self.size)
            } else {
                point(0., 0.)
            };
            let unit = self.size * self.scale / 200.;
            let gaze = point(unit * gaze.x * 18., unit * gaze.y * 17.);
            let sharp = window.scale_factor();
            let center = bounds.center();
            for ((name, drawing), color, moved) in
                [(&layers[0], body, Point::default()), (&layers[1], eyes, gaze)]
            {
                let place = TransformationMatrix::unit()
                    .translate((center + moved).scale(sharp))
                    .scale(size(self.scale, self.scale))
                    .translate(center.scale(-sharp));
                _ = window.paint_svg(bounds, name.clone(), Some(drawing), place, color, cx);
            }
        };
        spot.child(canvas(|_, _, _| (), paint).size_full())
    }
}

// Falls from the top and squashes as it lands. It stays still if the Mac is set to reduce motion.
fn hop(size_: Pixels) -> TimedTransformation {
    let pose = |up: f32, wide: f32, tall: f32| {
        Transformation::translate(point(px(0.), -size_ * up)).with_scaling(size(wide, tall))
    };
    TimedTransformation::new(HOP)
        .from(pose(0.2, 0.9, 0.96))
        .to(pose(-0.07, 1.06, 0.82))
        .with_easing(Easing::Quadratic)
        .alternate()
        .with_max_fps(60.)
}

// Shrinks and fades while the bot is up, and spreads as it lands.
fn breathe() -> TimedTransformation {
    let pose = |wide: f32, alpha: f32| Transformation::scale(size(wide, 1.)).with_alpha(alpha);
    TimedTransformation::new(HOP)
        .from(pose(0.55, 0.45))
        .to(pose(1., 1.))
        .with_easing(Easing::Quadratic)
        .alternate()
        .with_max_fps(60.)
}

// An ellipse of 1-bit dots, thinned out towards its edge with a 4 by 4 Bayer matrix.
fn dots(across: usize, down: usize) -> String {
    const BAYER: [[f32; 4]; 4] =
        [[0., 8., 2., 10.], [12., 4., 14., 6.], [3., 11., 1., 9.], [15., 7., 13., 5.]];
    let mut rects = String::new();
    for y in 0..down {
        for x in 0..across {
            let at = |i: usize, n: usize| (i as f32 + 0.5) / n as f32 * 2. - 1.;
            let (dx, dy) = (at(x, across), at(y, down));
            let density = (1. - dx * dx - dy * dy).max(0.).sqrt() * 0.9;
            if density > (BAYER[y % 4][x % 4] + 0.5) / 16. {
                rects += &format!(r#"<rect x="{x}" y="{y}" width="1" height="1"/>"#);
            }
        }
    }
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {across} {down}">{rects}</svg>"#
    )
}

fn toward(mouse: Point<Pixels>, size: Pixels) -> Point<f32> {
    let (x, y) = (f32::from(mouse.x), f32::from(mouse.y));
    let reach = x.hypot(y).max(f32::from(size) * 2.).max(1.);
    point(x / reach, y / reach)
}

#[cfg(test)]
mod tests {
    // Not everything, because GPUI has a test macro of its own.
    use super::{ALL, PAINTS, dots, eyes};

    const NUMO: &str = "<style>.numo{fill:#0a0a0a}.numo+g{fill:#fff}@media(prefers-color-scheme:dark){.numo{fill:#f4f4f4}.numo+g{fill:#1b1b1b}}</style>";

    fn drawing(shape: usize, color: usize) -> String {
        let (style, paint) = match color {
            0 => (NUMO, r#"class="numo""#.to_owned()),
            _ => ("", format!("fill=\"#{:06X}\"", PAINTS[color].1)),
        };
        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-100 -100 200 200">{style}<path {paint} d="{}"/><g fill="#fff">{}</g></svg>"##,
            ALL[shape].outline,
            eyes(&ALL[shape])
        )
    }

    #[test]
    fn a_shadow_is_dense_in_the_middle_and_empty_at_the_corners() {
        let shadow = dots(24, 4);
        let has = |x: usize, y: usize| shadow.contains(&format!(r#"x="{x}" y="{y}""#));
        assert!(!has(0, 0) && !has(23, 3), "corners stay empty");
        assert!(
            (8..16).filter(|&x| has(x, 1) || has(x, 2)).count() >= 7,
            "the middle is filled in"
        );
    }

    // Keeps the website's bots the same as the app's.
    // NUMO_DRAW=1 cargo test -p numo draws them again.
    #[test]
    fn the_website_has_the_same_bots() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../site/bots");
        for (shape, color) in [0, 4, 2, 7, 1, 6, 3, 8, 5].into_iter().enumerate() {
            let (path, drawing) = (folder.join(format!("{shape}.svg")), drawing(shape, color));
            if std::env::var_os("NUMO_DRAW").is_some() {
                std::fs::write(&path, &drawing).unwrap();
            }
            let saved = std::fs::read_to_string(&path).unwrap_or_default();
            assert_eq!(saved, drawing, "bot {shape} is out of date, so run this with NUMO_DRAW=1");
        }
    }
}
