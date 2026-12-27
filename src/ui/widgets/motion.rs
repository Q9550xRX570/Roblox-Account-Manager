//! Small animations.

use egui::{Context, Id, Ui};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Motion {
    #[default]
    Full,
    /// Windows is set to show no animations. Changes are visible at once.
    Jump,
    /// Turned off in the settings, together with the effects themselves.
    Off,
}

pub fn set_motion(ctx: &Context, motion: Motion) {
    ctx.data_mut(|data| data.insert_temp(Id::unique("motion"), motion));
}

pub fn motion(ctx: &Context) -> Motion {
    ctx.data(|data| data.get_temp(Id::unique("motion")))
        .unwrap_or_default()
}

/// Fast at first, then slower.
fn ease_out(progress: f32) -> f32 {
    1.0 - (1.0 - progress.clamp(0.0, 1.0)).powi(3)
}

/// Moves from the last value to `target`.
pub fn animate(ui: &Ui, id: Id, target: f32, seconds: f32) -> f32 {
    if motion(ui.ctx()) != Motion::Full {
        return target;
    }
    #[derive(Clone, Copy)]
    struct State {
        from: f32,
        to: f32,
        start: f64,
    }
    let now = ui.input(|input| input.time);
    let state = ui.data(|data| data.get_temp::<State>(id));
    let mut state = state.unwrap_or(State {
        from: target,
        to: target,
        start: f64::MIN,
    });
    let value = |state: &State| {
        let progress = ((now - state.start) as f32) / seconds;
        (
            state.from + (state.to - state.from) * ease_out(progress),
            progress < 1.0,
        )
    };
    if state.to != target {
        state = State {
            from: value(&state).0,
            to: target,
            start: now,
        };
    }
    let (value, moving) = value(&state);
    ui.data_mut(|data| data.insert_temp(id, state));
    if moving {
        ui.ctx().request_repaint();
    }
    value
}

/// Opacity of something that appeared `age` seconds ago.
pub fn fade_in(ui: &Ui, age: f32, seconds: f32) -> f32 {
    if age >= seconds || motion(ui.ctx()) != Motion::Full {
        return 1.0;
    }
    ui.ctx().request_repaint();
    ease_out(age / seconds)
}
