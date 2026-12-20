use std::{f32::consts::PI, time::Duration};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use numo_core::Look;

// Numo is the first of each, in plain black or white. Everyone else gets a blob and a colour.
pub const SHAPES: u8 = 9;
pub const COLORS: [u32; 9] =
    [0x2E6BFF, 0x7A4DFF, 0xE14FBF, 0xF7504A, 0xFF8126, 0xE9A100, 0x2BAF59, 0x0FA8A0, 0x9A6A4A];
// How many bumps a blob has, how deep they are and how far it's turned.
const BLOBS: [(f32, f32, f32); 8] = [
    (2., 0.10, 0.35),
    (5., 0.09, -PI / 2.),
    (4., 0.07, PI / 4.),
    (3., 0.12, -PI / 2.),
    (4., 0.14, 0.),
    (9., 0.035, 0.),
    (6., 0.075, 0.2),
    (2., 0.18, -0.2),
];
const EYE: (f32, f32) = (0.12, 0.2);

#[derive(IntoElement)]
pub struct Face {
    look: Look,
    size: Pixels,
    scale: f32,
    gaze: Point<f32>,
    follows: bool,
}

pub fn face(look: Look, size: Pixels) -> Face {
    Face { look, size, scale: 1., gaze: point(0., 0.), follows: false }
}

impl Face {
    // The window has to redraw when the mouse moves for this to be seen.
    pub fn follow_mouse(mut self) -> Self {
        self.follows = true;
        self
    }

    pub fn glancing(self, id: impl Into<ElementId>) -> AnyElement {
        let glance = Animation::new(Duration::from_millis(2400)).repeat();
        self.with_animation(id, glance, |mut face, time| {
            face.gaze = point((time * 2. * PI).sin() * 1.6, 0.);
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

pub fn ink(look: Look, cx: &App) -> Hsla {
    match COLORS.get(look.color.wrapping_sub(1) as usize) {
        Some(color) => rgb(*color).into(),
        None => cx.theme().foreground,
    }
}

impl RenderOnce for Face {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let body = ink(self.look, cx);
        let eyes = if self.look.color == 0 { cx.theme().background } else { white() };
        let paint = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
            let unit = bounds.size.width * 0.5 * self.scale;
            let at = |x: f32, y: f32| bounds.center() + point(unit * x, unit * y);
            let gaze = if self.follows {
                toward(window.mouse_position() - bounds.center(), unit)
            } else {
                self.gaze
            };
            let blob = BLOBS.get(self.look.shape.wrapping_sub(1) as usize);
            let outline = match blob {
                Some(&(bumps, depth, turn)) => ring(96, |angle| {
                    let reach = 1. - depth + depth * (bumps * (angle - turn)).cos();
                    (reach * angle.cos(), reach * angle.sin())
                }),
                None => arch(),
            };
            fill(outline.into_iter().map(|(x, y)| at(x, y)), body, window);
            for side in [-0.25, 0.25] {
                let (x, y) = (side + gaze.x * 0.13, -0.12 + gaze.y * 0.12);
                let eye = ring(24, |angle| (x + EYE.0 * angle.cos(), y + EYE.1 * angle.sin()));
                fill(eye.into_iter().map(|(x, y)| at(x, y)), eyes, window);
            }
        };
        canvas(|_, _, _| (), paint).flex_none().size(self.size)
    }
}

fn toward(mouse: Point<Pixels>, unit: Pixels) -> Point<f32> {
    let (x, y) = (f32::from(mouse.x), f32::from(mouse.y));
    let reach = x.hypot(y).max(f32::from(unit) * 4.).max(1.);
    point(x / reach * 1.4, y / reach * 1.4)
}

fn ring(points: usize, place: impl Fn(f32) -> (f32, f32)) -> Vec<(f32, f32)> {
    (0..points).map(|point| place(point as f32 / points as f32 * 2. * PI)).collect()
}

// The letter n, standing on two round feet.
fn arch() -> Vec<(f32, f32)> {
    let half_turn = |x: f32, y: f32, radius: f32, from: f32, to: f32| {
        (0..=24).map(move |step| {
            let angle = from + (to - from) * step as f32 / 24.;
            (x + radius * angle.cos(), y + radius * angle.sin())
        })
    };
    half_turn(0., -0.1, 0.84, PI, 2. * PI)
        .chain(half_turn(0.49, 0.6, 0.35, 0., PI))
        .chain(half_turn(0., 0.62, 0.14, 2. * PI, PI))
        .chain(half_turn(-0.49, 0.6, 0.35, 0., PI))
        .collect()
}

fn fill(points: impl Iterator<Item = Point<Pixels>>, color: Hsla, window: &mut Window) {
    let points: Vec<_> = points.collect();
    let mut path = PathBuilder::fill();
    path.add_polygon(&points, true);
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}
