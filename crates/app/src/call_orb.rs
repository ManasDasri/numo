use std::f32::consts::{PI, TAU};
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::component::{
    ActiveTheme as _, StyledExt as _, h_flex, live_region::LiveRegion, v_flex,
};
use gpui_kit::*;
use numo_core::Look;

use crate::face::{face, ink};

// The call stage: a pane of matte glass with the bot in it, lit by its own colour.
const WIDE: f32 = 320.;
const TALL: f32 = 292.;
const FACE: f32 = 136.;
// Two rings, then a rest, like a phone.
const RING: f32 = 2.4;
const BEATS: [f32; 2] = [0., 0.38];
const ENDING: f32 = 0.5;
// Each pool of light: where it starts round the core, how fast it turns, how far out it sits.
const POOLS: [(f32, f32, f32); 4] =
    [(0., 0.9, 0.24), (1.7, -0.7, 0.3), (3.4, 0.55, 0.2), (5., -1.1, 0.27)];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Ringing,
    Listening,
    Thinking,
    Speaking,
    Muted,
    Ended,
}

impl Phase {
    fn words(self) -> &'static str {
        match self {
            Phase::Ringing => "Calling…",
            Phase::Listening => "Listening",
            Phase::Thinking => "Thinking",
            Phase::Speaking => "Speaking",
            Phase::Muted => "Muted",
            Phase::Ended => "Call ended",
        }
    }
}

#[derive(IntoElement)]
pub struct CallOrb {
    id: ElementId,
    look: Look,
    phase: Phase,
    level: f32,
    status: Option<SharedString>,
    seconds: Option<u64>,
}

// `level` is how loud the side that's talking is, from 0 to 1: the mic while listening, the
// bot's voice while speaking.
pub fn call_orb(id: impl Into<ElementId>, look: Look, phase: Phase, level: f32) -> CallOrb {
    CallOrb { id: id.into(), look, phase, level, status: None, seconds: None }
}

impl CallOrb {
    // Words in place of the phase's own, such as "Mic test".
    pub fn status(mut self, status: impl Into<SharedString>) -> Self {
        self.status = Some(status.into());
        self
    }

    // How long the call has run, shown beside the status.
    pub fn seconds(mut self, seconds: u64) -> Self {
        self.seconds = Some(seconds);
        self
    }
}

// Kept between frames, so the light eases instead of jumping.
#[derive(Clone, Copy)]
struct Motion {
    last: Instant,
    since: Instant,
    phase: Phase,
    clock: f32,
    level: f32,
    // How much of each phase shows, so one fades into the next.
    mix: [f32; 6],
    // Running totals that speed up with the voice, so speeding up never jumps.
    swirl: f32,
    wave: f32,
}

impl Motion {
    fn new(phase: Phase) -> Self {
        let now = Instant::now();
        let mut mix = [0.; 6];
        mix[phase as usize] = 1.;
        Motion { last: now, since: now, phase, clock: 0., level: 0., mix, swirl: 0., wave: 0. }
    }

    fn step(&mut self, phase: Phase, level: f32, still: bool) {
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f32().min(0.1);
        self.last = now;
        if phase != self.phase {
            self.phase = phase;
            self.since = now;
        }
        if still {
            *self = Motion { last: now, since: self.since, ..Motion::new(phase) };
            return;
        }
        let ease = |tau: f32| 1. - (-dt / tau).exp();
        let level = level.clamp(0., 1.);
        // Quick to rise, slow to fall, like a meter.
        self.level += (level - self.level) * ease(if level > self.level { 0.06 } else { 0.25 });
        for (at, mix) in self.mix.iter_mut().enumerate() {
            let goal = if at == phase as usize { 1. } else { 0. };
            *mix += (goal - *mix) * ease(0.22);
        }
        self.clock += dt;
        let calm = 1. - self.of(Phase::Muted);
        self.swirl += dt * calm * (0.35 + 1.4 * self.of(Phase::Thinking) + 0.9 * self.level);
        self.wave += dt * (0.45 + 0.7 * self.level);
    }

    fn age(&self) -> f32 {
        self.since.elapsed().as_secs_f32()
    }

    fn of(&self, phase: Phase) -> f32 {
        self.mix[phase as usize]
    }

    fn ended(&self) -> f32 {
        ease_out((self.age() / ENDING).min(1.)) * self.of(Phase::Ended)
    }

    // How hard the last ring struck, fading fast.
    fn beat(&self) -> f32 {
        let at = self.age() % RING;
        let strike = |beat: &f32| if at >= *beat { (-(at - beat) * 4.).exp() } else { 0. };
        BEATS.iter().map(strike).fold(0., f32::max)
    }

    fn settled(&self) -> bool {
        match self.phase {
            Phase::Muted => self.of(Phase::Muted) > 0.995,
            Phase::Ended => self.age() > ENDING,
            _ => false,
        }
    }
}

impl RenderOnce for CallOrb {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let still = cx.reduce_motion();
        let (phase, level) = (self.phase, self.level);
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| Motion::new(phase));
        let m = state.update(cx, |m, _| {
            m.step(phase, level, still);
            *m
        });
        if !still && !m.settled() {
            window.request_animation_frame();
        }
        let theme = cx.theme();
        let dark = theme.is_dark();
        // A white core's light can't show on a light window, so it's a faint cool grey there.
        let light = match (self.look.color, dark) {
            (0, true) => rgb(0xF2F2F2).into(),
            (0, false) => hsla(0.62, 0.14, 0.5, 0.5),
            _ => ink(self.look, cx),
        };
        let scene = Scene { m, light, dark, veil: theme.background };

        let ended = m.ended();
        let lift = m.beat() * 5. * m.of(Phase::Ringing);
        let float = (m.clock * TAU / 4.6).sin() * 2.5 * (1. - m.of(Phase::Muted) - ended).max(0.);
        let top = (TALL - FACE) / 2. - lift + float + 8. * ended;
        let bot = face(self.look, px(FACE));
        let bot = if matches!(phase, Phase::Thinking | Phase::Speaking) && !still {
            bot.thinking(self.id.clone())
        } else if matches!(phase, Phase::Listening) {
            bot.follow_mouse().into_any_element()
        } else {
            bot.into_any_element()
        };

        // Matte glass: a faint sheen from above, light on the top edge, a soft shadow below.
        let (top_tint, foot_tint, edge, drop) = if dark {
            (
                white().opacity(0.075),
                white().opacity(0.025),
                white().opacity(0.1),
                black().opacity(0.45),
            )
        } else {
            (white().opacity(0.9), white().opacity(0.6), white(), hsla(0.62, 0.3, 0.2, 0.12))
        };
        let shadow = |color, y: f32, blur: f32, inset| BoxShadow {
            color,
            offset: point(px(0.), px(y)),
            blur_radius: px(blur),
            spread_radius: px(0.),
            inset,
        };
        let pane = div()
            .relative()
            .flex_none()
            .w(px(WIDE))
            .h(px(TALL))
            .rounded(px(40.))
            .overflow_hidden()
            .bg(linear_gradient(
                180.,
                linear_color_stop(top_tint, 0.),
                linear_color_stop(foot_tint, 1.),
            ))
            .shadow(vec![
                shadow(drop, 14., 30., false),
                shadow(edge, 1., 0., true),
                shadow(
                    if dark { white().opacity(0.04) } else { black().opacity(0.04) },
                    -1.,
                    0.,
                    true,
                ),
            ])
            .child(canvas(|_, _, _| (), move |b, _, w, _| scene.paint(b, false, w)).size_full())
            .child(
                div()
                    .absolute()
                    .left(px((WIDE - FACE) / 2.))
                    .top(px(top))
                    .opacity(1. - ended)
                    .child(bot),
            )
            .child(
                canvas(|_, _, _| (), move |b, _, w, _| scene.paint(b, true, w))
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
            );

        let status = self.status.unwrap_or_else(|| phase.words().into());
        let time = self.seconds.map(|seconds| {
            div()
                .text_color(theme.muted_foreground)
                .font_features(FontFeatures(Arc::new(vec![("tnum".into(), 1)])))
                .child(format!("{}:{:02}", seconds / 60, seconds % 60))
        });
        v_flex().flex_none().items_center().gap_4().opacity(1. - ended).child(pane).child(
            h_flex()
                .gap_2()
                .text_base()
                .child(
                    LiveRegion::new("call-status", status)
                        .font_medium()
                        .text_color(theme.foreground),
                )
                .children(time),
        )
    }
}

#[derive(Clone, Copy)]
struct Scene {
    m: Motion,
    light: Hsla,
    dark: bool,
    veil: Hsla,
}

impl Scene {
    fn paint(&self, bounds: Bounds<Pixels>, front: bool, window: &mut Window) {
        let m = &self.m;
        let c = bounds.center();
        let ended = m.ended();
        let muted = m.of(Phase::Muted);
        // Light shows less on a light pane, so it's drawn stronger there, and grey while muted.
        let strength = if self.dark { 1.2 } else { 1.4 };
        let lift = if self.dark { 0.06 } else { 0. };
        let tint = Hsla {
            s: self.light.s * (1. - 0.85 * muted),
            l: (self.light.l + lift).min(0.9),
            ..self.light
        };
        let glow = |alpha: f32| tint.opacity((alpha * strength).clamp(0., 1.));
        if !front {
            let breath = 0.5 + 0.5 * (m.clock * TAU / 4.).sin();
            let shine = m.of(Phase::Ringing) * (0.4 + 0.6 * m.beat())
                + m.of(Phase::Listening) * (0.32 + 0.1 * breath + 0.68 * m.level)
                + m.of(Phase::Thinking) * (0.5 + 0.15 * breath)
                + m.of(Phase::Speaking) * (0.38 + 0.62 * m.level)
                + muted * 0.22;
            let shine = shine * (1. - ended);
            // How far the pools drift from the core: gathered while listening, pushed out by speech.
            let spread = m.of(Phase::Ringing) * (0.8 + 0.9 * m.beat())
                + m.of(Phase::Listening) * (0.6 + 0.7 * m.level)
                + m.of(Phase::Thinking) * 1.25
                + m.of(Phase::Speaking) * (0.9 + 1.4 * m.level)
                + muted * 0.3;
            let spread = spread * (1. - ended);

            // A few soft pools of light drift round the core and melt into one liquid glow.
            for (at, (start, speed, out)) in POOLS.into_iter().enumerate() {
                let angle = start + m.swirl * speed;
                let wobble = 1. + 0.35 * (m.clock * (0.5 + 0.13 * at as f32) + start).sin();
                let reach = FACE * out * spread * wobble;
                let p = c + point(px(angle.cos() * reach), px(angle.sin() * reach * 0.8));
                let r =
                    FACE * (0.24 + 0.03 * at as f32) * (0.85 + 0.3 * shine) * (1. - 0.5 * ended);
                soft(window, p, r, r * 0.7, glow(0.42 * shine));
            }
            soft(window, c, FACE * 0.36, FACE * 0.2, glow(0.6 * shine));

            // Ringing and speaking send soft swells of light out through the glass.
            let ringing = m.of(Phase::Ringing);
            if ringing > 0.01 {
                let at = m.age() % RING;
                for beat in BEATS {
                    let t = (at - beat) / 1.4;
                    if (0. ..1.).contains(&t) {
                        let r = FACE * (0.45 + 0.5 * ease_out(t));
                        soft(window, c, r, FACE * 0.2, glow(0.4 * (1. - t).powi(2) * ringing));
                    }
                }
            }
            let speaking = m.of(Phase::Speaking);
            if speaking > 0.01 {
                for k in 0..2 {
                    let t = (m.wave + k as f32 / 2.).fract();
                    let r = FACE * (0.45 + 0.4 * t);
                    let alpha = (1. - t).powf(1.5) * (0.1 + 0.9 * m.level) * speaking;
                    soft(window, c, r, FACE * 0.18, glow(0.24 * alpha));
                }
            }
        }

        // Thinking: two specks of light orbit on a tilted path, passing behind and in front.
        let thinking = m.of(Phase::Thinking) * (1. - ended);
        if thinking > 0.01 {
            for speck in 0..2 {
                let angle = m.clock * TAU / 3.2 + speck as f32 * PI;
                if (angle.sin() > 0.) != front {
                    continue;
                }
                let (x, y) = (angle.cos() * FACE * 0.68, angle.sin() * FACE * 0.18);
                let tilt = -0.3_f32;
                let p = point(x * tilt.cos() - y * tilt.sin(), x * tilt.sin() + y * tilt.cos());
                let p = c + point(px(p.x), px(p.y));
                let near = 0.5 + 0.5 * angle.sin();
                let r = 2.6 + 1.6 * near;
                soft(window, p, r * 2.2, r * 2., glow(0.35 * thinking));
                disc(window, p, r, glow((0.55 + 0.45 * near) * thinking));
            }
        }

        // Muted: the bot sinks behind frosted glass.
        if front && muted > 0.01 {
            let mist = BoxShadow {
                color: self.veil.opacity(0.5 * muted),
                offset: point(px(0.), px(0.)),
                blur_radius: px(10.),
                spread_radius: px(0.),
                inset: false,
            };
            let bounds = Bounds::centered_at(c, size(px(FACE + 10.), px(FACE + 10.)));
            window.paint_drop_shadows(bounds, Corners::all(px(FACE * 0.32)), &[mist]);
        }
    }
}

// A blurred disc of light.
fn soft(window: &mut Window, c: Point<Pixels>, r: f32, blur: f32, color: Hsla) {
    let shadow = BoxShadow {
        color,
        offset: point(px(0.), px(0.)),
        blur_radius: px(blur),
        spread_radius: px(0.),
        inset: false,
    };
    let bounds = Bounds::centered_at(c, size(px(2. * r), px(2. * r)));
    window.paint_drop_shadows(bounds, Corners::all(px(r)), &[shadow]);
}

fn disc(window: &mut Window, c: Point<Pixels>, r: f32, color: Hsla) {
    let bounds = Bounds::centered_at(c, size(px(2. * r), px(2. * r)));
    window.paint_quad(fill(bounds, color).corner_radii(px(r)));
}

fn ease_out(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

#[cfg(test)]
mod tests {
    use super::{Motion, Phase};

    #[test]
    fn the_light_eases_to_the_voice_and_the_next_phase() {
        let mut motion = Motion::new(Phase::Listening);
        for _ in 0..60 {
            motion.last -= std::time::Duration::from_millis(16);
            motion.step(Phase::Speaking, 1., false);
        }
        assert!(motion.level > 0.95 && motion.of(Phase::Speaking) > 0.95);
        motion.step(Phase::Muted, 1., true);
        assert_eq!((motion.level, motion.of(Phase::Muted)), (0., 1.));
    }
}
