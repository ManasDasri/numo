use std::{sync::LazyLock, time::Duration};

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
const ALL: [Shape; Look::SHAPES as usize] = [
    Shape { name: "Numo", eyes: (0., -10.), foot: 94., outline: "M0 -94C80 -94 94 -80 94 0 94 80 80 94 0 94 -80 94 -94 80 -94 0 -94 -80 -80 -94 0 -94Z" },
    Shape { name: "Circle", eyes: (0., -12.), foot: 96., outline: "M0 -96C53 -96 96 -53 96 0 96 53 53 96 0 96 -53 96 -96 53 -96 0 -96 -53 -53 -96 0 -96Z" },
    Shape { name: "Clover", eyes: (0., -8.), foot: 95., outline: "M0 -80C38 -130 130 -38 80 0 130 38 38 130 0 80 -38 130 -130 38 -80 0 -130 -38 -38 -130 0 -80Z" },
    Shape { name: "Pebble", eyes: (2., 2.), foot: 92., outline: "M14 -90C58 -88 98 -24 97 24 96 72 52 92 0 92 -54 92 -96 74 -96 30 -96 -18 -34 -92 14 -90Z" },
    Shape { name: "Drop", eyes: (0., 18.), foot: 96., outline: "M0 -97C12 -97 22 -88 32 -72 56 -36 84 -4 84 28 84 68 46 96 0 96 -46 96 -84 68 -84 28 -84 -4 -56 -36 -32 -72 -22 -88 -12 -97 0 -97Z" },
    Shape { name: "Star", eyes: (0., -6.), foot: 83., outline: "M0 -96C10 -96 20 -89 26 -81 33 -73 37 -64 43 -60 50 -55 59 -54 69 -50 79 -46 88 -39 91 -30 94 -20 91 -9 85 0 79 9 73 15 70 23 68 30 69 39 69 50 68 61 65 72 56 78 48 84 37 84 26 81 16 78 8 74 0 74 -8 74 -16 78 -26 81 -37 84 -48 84 -56 78 -65 72 -68 61 -69 50 -69 39 -68 30 -70 23 -73 15 -79 9 -85 0 -91 -9 -94 -20 -91 -30 -88 -39 -79 -46 -69 -50 -59 -54 -50 -55 -43 -60 -37 -64 -33 -73 -26 -81 -20 -89 -10 -96 0 -96Z" },
    Shape { name: "Tall", eyes: (0., -26.), foot: 97., outline: "M0 -97C56 -97 72 -76 72 0 72 76 56 97 0 97 -56 97 -72 76 -72 0 -72 -76 -56 -97 0 -97Z" },
    Shape { name: "Dome", eyes: (0., 4.), foot: 80., outline: "M-96 38C-96 -36 -54 -80 0 -80 54 -80 96 -36 96 38 96 66 82 80 54 80 54 80 -54 80 -54 80 -82 80 -96 66 -96 38Z" },
    Shape { name: "Wide", eyes: (0., -8.), foot: 74., outline: "M0 -74C70 -74 97 -62 97 0 97 62 70 74 0 74 -70 74 -97 62 -97 0 -97 -62 -70 -74 0 -74Z" },
    Shape { name: "Peak", eyes: (0., 30.), foot: 86., outline: "M0 -90C16 -90 26 -74 40 -48 62 -8 94 34 94 58 94 80 74 86 0 86 -74 86 -94 80 -94 58 -94 34 -62 -8 -40 -48 -26 -74 -16 -90 0 -90Z" },
    Shape { name: "Onion", eyes: (0., 20.), foot: 94., outline: "M8 -98C16 -94 12 -84 8 -78 6 -74 10 -70 20 -64 60 -48 88 -18 88 18 88 62 50 94 0 94 -50 94 -88 62 -88 18 -88 -22 -56 -54 -16 -68 -4 -74 -2 -86 8 -98Z" },
    Shape { name: "Cloud", eyes: (0., 18.), foot: 84., outline: "M-62 84A42 42 0 0 1 -64 4A46 46 0 0 1 -4 -46A44 44 0 0 1 64 4A42 42 0 0 1 62 84Z" },
];
pub const SHAPES: u8 = ALL.len() as u8;

// The first is black in light mode and white in dark mode.
const PAINTS: [(&str, u32); Look::COLORS as usize] = [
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

// A name to keep it under, and its SVG.
type Drawing = (SharedString, Vec<u8>);

const HOP: Duration = Duration::from_millis(600);
// Still bots this big stand on a shadow. Smaller ones only get one while they hop.
const GROUNDED: f32 = 64.;

// A soft oval that fades out to its edge.
const SHADOW: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 20"><defs><radialGradient id="s"><stop offset="0" stop-opacity="0.55"/><stop offset="1" stop-opacity="0"/></radialGradient></defs><ellipse cx="50" cy="10" rx="50" ry="10" fill="url(#s)"/></svg>"#;

// A bot is a lantern: a dark shell, a core that glows in its colour, and two dark eyes.
const CORE: f32 = 0.64;
const SHELL: u32 = 0x232327;
const RIM: u32 = 0x4A4A52;
const EYES: u32 = 0x0B0B0C;
// The core of a bot painted black or white glows white whatever the mode, as the shell is dark.
const WHITE: u32 = 0xF2F2F2;
// Light falling on the top of the core. Drawn white, so only how much shows comes from here.
const SHINE: &str = r##"<defs><linearGradient id="shine" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff" stop-opacity=".55"/><stop offset=".6" stop-color="#fff" stop-opacity="0"/></linearGradient></defs>"##;

// Each shape's rim, shell, core, shine and eyes, as drawings GPUI can keep and tint one colour
// each. Free-form paths cost far more memory.
static LAYERS: LazyLock<Vec<[Drawing; 5]>> = LazyLock::new(|| {
    let drawing = |shape: &Shape, part: &str, inside: String| {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-100 -100 200 200">{inside}</svg>"#
        );
        (format!("{}-{part}", shape.name).into(), svg.into_bytes())
    };
    let layers = ALL.iter().map(|shape| {
        let d = shape.outline;
        [
            drawing(
                shape,
                "rim",
                format!(r##"<path fill="none" stroke="#000" stroke-width="3" d="{d}"/>"##),
            ),
            drawing(shape, "shell", format!(r#"<path d="{d}"/>"#)),
            drawing(shape, "core", format!(r#"<path transform="scale({CORE})" d="{d}"/>"#)),
            drawing(
                shape,
                "shine",
                format!(r#"{SHINE}<path transform="scale({CORE})" fill="url(#shine)" d="{d}"/>"#),
            ),
            drawing(shape, "eyes", eyes(shape)),
        ]
    });
    layers.collect()
});

// The eyes sit in the core, so they're placed and sized with it.
fn eyes(shape: &Shape) -> String {
    let (x, y) = (shape.eyes.0 * CORE, shape.eyes.1 * CORE);
    let eye = |x: f32| format!(r#"<ellipse cx="{x}" cy="{y}" rx="8.5" ry="15"/>"#);
    eye(x - 18.) + &eye(x + 18.)
}

#[derive(IntoElement)]
pub struct Face {
    look: Look,
    size: Pixels,
    scale: f32,
    follows: bool,
    hops: bool,
    // How brightly the core glows, from dark to full.
    lit: f32,
}

pub fn face(look: Look, size: Pixels) -> Face {
    Face { look, size, scale: 1., follows: false, hops: false, lit: 1. }
}

pub fn shape_name(shape: u8) -> &'static str {
    ALL[shape as usize % ALL.len()].name
}

pub fn color_name(color: u8) -> &'static str {
    PAINTS[color as usize % PAINTS.len()].0
}

// The colour its core glows.
fn glow(look: Look) -> Hsla {
    match look.color % COLORS {
        0 => rgb(WHITE).into(),
        color => rgb(PAINTS[color as usize].1).into(),
    }
}

pub fn ink(look: Look, cx: &App) -> Hsla {
    match look.color % COLORS {
        0 => cx.theme().foreground,
        color => rgb(PAINTS[color as usize].1).into(),
    }
}

impl Face {
    fn shadow(&self, shape: &Shape, color: Hsla) -> Svg {
        let side = f32::from(self.size);
        let (wide, tall) = (side * 0.8, side * 0.16);
        let foot = side * (0.5 + shape.foot / 200.);
        let shadow = svg()
            .data(SHADOW)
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

    // The core lights up after `after` milliseconds, then stays lit.
    pub fn lighting(self, id: impl Into<ElementId>, after: u64) -> AnyElement {
        let whole = 900 + after;
        let light = move |time: f32| {
            let time = ((time * whole as f32 - after as f32) / 900.).clamp(0., 1.);
            1. - (1. - time).powi(3)
        };
        let light = Animation::new(Duration::from_millis(whole)).with_easing(light);
        self.with_animation(id, light, |mut face, lit| {
            face.lit = 0.08 + 0.92 * lit;
            face
        })
        .into_any_element()
    }

    // The core brightens and dims while the bot thinks or works.
    pub fn thinking(self, id: impl Into<ElementId>) -> AnyElement {
        let breath = Animation::new(Duration::from_millis(1600)).repeat();
        self.with_animation(id, breath, |mut face, time| {
            face.lit = 0.45 + 0.55 * (1. - (time * 2. - 1.).abs());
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
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let core = glow(self.look).opacity(self.lit);
        let colors =
            [rgb(RIM).into(), rgb(SHELL).into(), core, white().opacity(self.lit), rgb(EYES).into()];
        let layers = &LAYERS[self.look.shape as usize % ALL.len()];
        let shape = &ALL[self.look.shape as usize % ALL.len()];
        let spot = div().relative().flex_none().size(self.size);
        // The shadow takes a little of the core's light.
        let spot = if self.hops || f32::from(self.size) >= GROUNDED {
            spot.child(self.shadow(shape, core.opacity(0.45)))
        } else {
            spot
        };
        if self.hops {
            let hop = hop(self.size);
            let layer = |((_, drawing), color): (&Drawing, Hsla)| {
                svg()
                    .data(drawing)
                    .absolute()
                    .size_full()
                    .text_color(color)
                    .with_timed_transformation(hop)
            };
            return spot.children(layers.iter().zip(colors).map(layer));
        }
        let paint = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, cx: &mut App| {
            let gaze = if self.follows {
                toward(window.mouse_position() - bounds.center(), self.size)
            } else {
                point(0., 0.)
            };
            let unit = self.size * self.scale / 200.;
            let gaze = point(unit * gaze.x * 12., unit * gaze.y * 11.);
            let sharp = window.scale_factor();
            let center = bounds.center();
            for (at, ((name, drawing), color)) in layers.iter().zip(colors).enumerate() {
                // Only the eyes follow the mouse.
                let moved = if at == 4 { gaze } else { Point::default() };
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

fn toward(mouse: Point<Pixels>, size: Pixels) -> Point<f32> {
    let (x, y) = (f32::from(mouse.x), f32::from(mouse.y));
    let reach = x.hypot(y).max(f32::from(size) * 2.).max(1.);
    point(x / reach, y / reach)
}

#[cfg(test)]
mod tests {
    // Not everything, because GPUI has a test macro of its own.
    use super::{ALL, CORE, EYES, PAINTS, RIM, SHELL, SHINE, WHITE, eyes};

    fn drawing(shape: usize, color: usize) -> String {
        let core = if color == 0 { WHITE } else { PAINTS[color].1 };
        let d = ALL[shape].outline;
        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-100 -100 200 200">{SHINE}<path fill="#{SHELL:06X}" stroke="#{RIM:06X}" stroke-width="3" d="{d}"/><path fill="#{core:06X}" transform="scale({CORE})" d="{d}"/><path fill="url(#shine)" transform="scale({CORE})" d="{d}"/><g fill="#{EYES:06X}">{}</g></svg>"##,
            eyes(&ALL[shape])
        )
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
