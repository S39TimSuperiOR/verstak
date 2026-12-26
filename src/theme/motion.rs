//! Движение: кривые как в CSS, плавные переходы и часы живого фона.
//! Двигаем только нарисованное — раскладка и места щелчков не меняются.

use eframe::egui::{emath::TSTransform, layers::ShapeIdx, Context, Id, Rect, Ui, UiBuilder, Vec2};
use std::sync::atomic::{AtomicBool, Ordering};

/// cubic-bezier(x1, y1, x2, y2)
#[derive(Clone, Copy)]
pub struct Curve(pub f32, pub f32, pub f32, pub f32);

pub const OUT: Curve = Curve(0.0, 0.0, 0.58, 1.0);
pub const IN_OUT: Curve = Curve(0.42, 0.0, 0.58, 1.0);
/// быстро пройти почти весь путь и мягко остановиться
pub const SETTLE: Curve = Curve(0.22, 1.0, 0.36, 1.0);
pub const SLIDE: Curve = Curve(0.32, 0.72, 0.0, 1.0);
/// с перелётом: значок «подпрыгивает»
pub const SPRING: Curve = Curve(0.34, 1.56, 0.64, 1.0);
pub const DRIFT: Curve = Curve(0.45, 0.05, 0.55, 0.95);

impl Curve {
    pub fn at(self, x: f32) -> f32 {
        if x.is_nan() || x <= 0.0 {
            return 0.0;
        }
        if x >= 1.0 {
            return 1.0;
        }
        let f = |a: f32, b: f32, t: f32| {
            let u = 1.0 - t;
            3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
        };
        let (mut lo, mut hi, mut t) = (0.0, 1.0, x);
        for _ in 0..16 {
            let d = f(self.0, self.2, t) - x;
            if d.abs() < 1e-4 {
                break;
            }
            if d > 0.0 { hi = t } else { lo = t }
            t = (lo + hi) / 2.0;
        }
        f(self.1, self.3, t)
    }
}

/// В Windows выключены «Эффекты анимации»: ничего не ездит и не плывёт, остаются короткие смены цвета
static CALM: AtomicBool = AtomicBool::new(false);

pub fn set_calm(on: bool) {
    CALM.store(on, Ordering::Relaxed);
}

pub fn calm() -> bool {
    CALM.load(Ordering::Relaxed)
}

/// 0 → 1, пока `on`, и обратно тем же путём
pub fn ease(ctx: &Context, id: Id, on: bool, secs: f32, curve: Curve) -> f32 {
    curve.at(ctx.animate_bool_with_time(id, on, if calm() { secs.min(0.15) } else { secs }))
}

/// Время этого кадра, секунды
pub fn now(ctx: &Context) -> f64 {
    ctx.input(|i| i.time)
}

/// Когда `value` менялось в последний раз. При первом показе — «давно»: появление на экране не переход
pub fn changed<T: PartialEq + Clone + Send + Sync + 'static>(ctx: &Context, id: Id, value: T) -> f64 {
    let t = now(ctx);
    ctx.data_mut(|d| {
        let s = d.get_temp_mut_or_insert_with(id, || (value.clone(), f64::NEG_INFINITY));
        if s.0 != value {
            *s = (value, t);
        }
        s.1
    })
}

/// Число, которое плавно переезжает к новой цели
pub fn glide(ctx: &Context, id: Id, target: f32, secs: f32, curve: Curve) -> f32 {
    let t = now(ctx);
    let at = |s: &(f32, f32, f64)| s.0 + (s.1 - s.0) * curve.at((t - s.2) as f32 / secs);
    let (value, moving) = ctx.data_mut(|d| {
        let s = d.get_temp_mut_or_insert_with(id, || (target, target, f64::NEG_INFINITY));
        if (s.1 - target).abs() > 0.05 {
            *s = if calm() { (target, target, f64::NEG_INFINITY) } else { (at(s), target, t) };
        }
        (at(s), t - s.2 < secs as f64)
    });
    if moving {
        ctx.request_repaint();
    }
    value
}

/// Масштаб значка, который только что включили: 1 → 1.24 → 1
pub fn pop(ctx: &Context, id: Id, on: bool, secs: f32) -> f32 {
    let x = ((now(ctx) - changed(ctx, id, on)) / secs as f64) as f32;
    if !on || calm() || x >= 1.0 {
        return 1.0;
    }
    ctx.request_repaint();
    1.0 + 0.24 * if x < 0.5 { SPRING.at(x * 2.0) } else { 1.0 - SPRING.at(x * 2.0 - 1.0) }
}

/// Сила света, пока идёт работа: плавно гаснет до `low` и возвращается. Начатый вдох всегда доводит до конца
pub fn breath(ctx: &Context, id: Id, busy: bool, secs: f32, low: f32) -> f32 {
    if calm() {
        return 1.0;
    }
    let now = now(ctx);
    let mut run = ctx.data(|d| d.get_temp::<(f64, f64)>(id)); // когда начали и когда остановиться
    if let Some((from, end)) = &mut run {
        if busy {
            *end = *from + (((now - *from) / secs as f64).floor() + 1.0) * secs as f64;
        }
    } else if busy {
        run = Some((now, now + secs as f64));
    }
    let run = run.filter(|(_, end)| now < *end);
    ctx.data_mut(|d| match run {
        Some(r) => _ = d.insert_temp(id, r),
        None => d.remove::<(f64, f64)>(id),
    });
    let Some((from, _)) = run else { return 1.0 };
    ctx.request_repaint_after(std::time::Duration::from_millis(33));
    let x = ((now - from) / secs as f64) as f32;
    1.0 - (1.0 - low) * 0.5 * (1.0 - (x * std::f32::consts::TAU).cos())
}

/// Начало нарисованного: всё, что появится после, можно сдвинуть через `move_from`
pub fn mark(ui: &Ui) -> ShapeIdx {
    ui.ctx().graphics_mut(|g| g.entry(ui.layer_id()).next_idx())
}

pub fn move_from(ui: &Ui, from: ShapeIdx, t: TSTransform) {
    if t != TSTransform::IDENTITY {
        ui.ctx().graphics_mut(|g| {
            let list = g.entry(ui.layer_id());
            let to = list.next_idx();
            // после привязки к пикселям: в движении картинка не дёргается по пикселю
            list.transform_after_rounding_range(from, to, t);
        });
    }
}

/// Подъём на целое число пикселей: в поднятом виде текст такой же чёткий
pub fn lift(ui: &Ui, points: f32, k: f32) -> TSTransform {
    if calm() || k <= 0.0 || points == 0.0 {
        return TSTransform::IDENTITY;
    }
    let ppp = ui.pixels_per_point();
    TSTransform::from_translation(Vec2::new(0.0, -(points * ppp).round() / ppp * k))
}

/// Сжатие к середине `rect`
pub fn squeeze(rect: Rect, scale: f32) -> TSTransform {
    if calm() || scale == 1.0 {
        return TSTransform::IDENTITY;
    }
    TSTransform::new(rect.center().to_vec2() * (1.0 - scale), scale)
}

/// Как появляются строки: когда началось, задержка между соседними, время одной, откуда приезжает
#[derive(Clone, Copy)]
pub struct Cascade {
    pub since: f64,
    pub step: f32,
    pub secs: f32,
    pub dy: f32,
}

/// Строка номер `i` проявляется и встаёт на место
pub fn enter<R>(ui: &mut Ui, c: &Cascade, i: usize, add: impl FnOnce(&mut Ui) -> R) -> R {
    // дальние строки не ждут своей очереди вечно
    let x = ((now(ui.ctx()) - c.since) as f32 - i.min(14) as f32 * c.step) / c.secs;
    let k = if calm() { 1.0 } else { OUT.at(x) };
    ui.scope(|ui| {
        if k < 1.0 {
            ui.ctx().request_repaint();
            ui.multiply_opacity(k);
        }
        let from = mark(ui);
        let r = add(ui);
        if k < 1.0 {
            move_from(ui, from, TSTransform::from_translation(Vec2::new(0.0, c.dy * (1.0 - k))));
        }
        r
    })
    .inner
}

/// Раскрывающийся блок: высота плавно растёт, пока `open`; закрытый не рисуется вовсе
pub fn reveal(ui: &mut Ui, id: Id, open: bool, secs: f32, curve: Curve, add: impl FnOnce(&mut Ui)) {
    let k = curve.at(ui.ctx().animate_bool_with_time(id.with("open"), open, if calm() { 0.0 } else { secs }));
    if k <= 0.0 {
        return;
    }
    let (top, width) = (ui.cursor().min, ui.available_width());
    let known: Option<f32> = ui.data(|d| d.get_temp(id.with("height")));
    let mut child = ui.new_child(UiBuilder::new().scope_id(id).max_rect(Rect::from_min_size(top, Vec2::new(width, f32::INFINITY))));
    if k < 1.0 {
        // высота ещё не известна — первый кадр только измеряет
        let shown = Rect::from_min_size(top, Vec2::new(width, known.unwrap_or(0.0) * k));
        child.set_clip_rect(ui.clip_rect().intersect(shown.expand2(Vec2::new(4.0, 0.0))));
    }
    add(&mut child);
    let height = child.min_rect().height();
    if known != Some(height) {
        ui.data_mut(|d| d.insert_temp(id.with("height"), height));
    }
    ui.allocate_space(Vec2::new(width, if k < 1.0 && known.is_none() { 0.0 } else { height * k }));
}

// ------------------------------------------------------------------ часы живого фона

#[derive(Clone, Copy, Default)]
pub struct Clock {
    /// секунды, которые панель была открыта и активна
    pub t: f32,
    /// сейчас идут: можно тратить кадры на то, что движется само
    pub run: bool,
    seen: f64,
}

fn clock_id() -> Id {
    Id::unique("theme-clock")
}

/// Один раз за кадр. Стоят, пока окно неактивно: фон замирает и видеокарта отдыхает
pub fn tick(ctx: &Context, run: bool) -> Clock {
    let t = now(ctx);
    ctx.data_mut(|d| {
        let c = d.get_temp_mut_or_default::<Clock>(clock_id());
        if run && c.run {
            c.t += (t - c.seen).clamp(0.0, 0.25) as f32;
        }
        (c.run, c.seen) = (run, t);
        *c
    })
}

pub fn clock(ctx: &Context) -> Clock {
    ctx.data(|d| d.get_temp(clock_id())).unwrap_or_default()
}

/// Туда и обратно: 0 → 1 → 0, каждый путь — `secs`
pub fn swing(t: f32, secs: f32) -> f32 {
    let x = (t / secs).rem_euclid(2.0);
    DRIFT.at(1.0 - (x - 1.0).abs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_match_css() {
        // значения из браузера: cubic-bezier(0.25, 0.1, 0.25, 1) — «ease»
        let ease = Curve(0.25, 0.1, 0.25, 1.0);
        for (x, y) in [(0.0, 0.0), (0.25, 0.4085), (0.5, 0.8024), (0.75, 0.9604), (1.0, 1.0)] {
            assert!((ease.at(x) - y).abs() < 2e-3, "{x}: {}", ease.at(x));
        }
        assert!((IN_OUT.at(0.5) - 0.5).abs() < 1e-3);
        let peak = (0..100).map(|i| SPRING.at(i as f32 / 100.0)).fold(0.0, f32::max);
        assert!(peak > 1.05 && peak < 1.2, "перелёт {peak}");
        assert_eq!(SETTLE.at(f32::NAN), 0.0);
    }

    #[test]
    fn swing_goes_there_and_back() {
        assert!(swing(0.0, 18.0).abs() < 1e-4);
        assert!((swing(18.0, 18.0) - 1.0).abs() < 1e-3);
        assert!(swing(36.0, 18.0).abs() < 1e-3);
        assert!((swing(9.0, 18.0) - swing(27.0, 18.0)).abs() < 1e-3);
    }
}
