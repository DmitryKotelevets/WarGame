//! Скорость поворота в градусах превращается в шаг за тик.
//!
//! Симуляция поворачивает курс через косинус и синус шага
//! (`sim::turning`), а человек пишет в файле градусы в секунду. Синус
//! и косинус считаются здесь рядом Тейлора в `Fixed`. Готовые `f64::sin`
//! и `f64::cos` не подходят: их последние знаки зависят от системы, и один
//! файл дал бы на Mac и на Windows разные миры.

use sim::fixed::Fixed;
use sim::unit_stats::Turning;

/// Поворот с постоянной скоростью. Угол дан тысячными долями градуса
/// в секунду. Ряд рассчитан на шаг до 30° за тик, то есть до 900°
/// в секунду; границу проверяет разбор.
pub fn turning_from_speed(millidegrees_per_second: i32) -> Turning {
    let ticks = i32::try_from(sim::TICKS_PER_SECOND).expect("30 помещается в i32");
    let degrees_per_tick = Fixed::from_ratio(millidegrees_per_second, 1000 * ticks);
    // π / 180 = 0,017453293: столько радиан в градусе.
    let step = degrees_per_tick * Fixed::from_ratio(17_453_293, 1_000_000_000);
    // «Дошёл» на один процент шире шага: иначе округление оставляло бы
    // хвост в долю градуса (см. `Turning::PerTick`).
    let reach = step * Fixed::from_ratio(101, 100);
    Turning::PerTick {
        reach_cos: cos(reach),
        step_cos: cos(step),
        step_sin: sin(step),
    }
}

/// Синус угла в радианах: x − x³/6 + x⁵/120 − x⁷/5040. Дальние члены при
/// углах до 30° меньше одной стомиллионной.
fn sin(x: Fixed) -> Fixed {
    let x2 = x * x;
    let x3 = x2 * x;
    let x5 = x3 * x2;
    let x7 = x5 * x2;
    x - x3 / Fixed::from_int(6) + x5 / Fixed::from_int(120) - x7 / Fixed::from_int(5040)
}

/// Косинус угла в радианах: 1 − x²/2 + x⁴/24 − x⁶/720 + x⁸/40320.
fn cos(x: Fixed) -> Fixed {
    let x2 = x * x;
    let x4 = x2 * x2;
    let x6 = x4 * x2;
    let x8 = x4 * x4;
    Fixed::ONE - x2 / Fixed::from_int(2) + x4 / Fixed::from_int(24) - x6 / Fixed::from_int(720)
        + x8 / Fixed::from_int(40_320)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Число `Fixed` дробным, для сверки с `f64`. Только в тесте.
    #[allow(clippy::float_arithmetic)]
    fn to_f64(value: Fixed) -> f64 {
        value.raw() as f64 / 4_294_967_296.0
    }

    #[test]
    #[allow(clippy::float_arithmetic)]
    fn sine_and_cosine_match_the_library_ones() {
        for degrees_per_second in [5, 30, 90, 180, 450, 900] {
            let angle = f64::from(degrees_per_second) / 30.0;
            match turning_from_speed(degrees_per_second * 1000) {
                Turning::Instant => panic!("поворот должен быть постепенным"),
                Turning::PerTick {
                    reach_cos,
                    step_cos,
                    step_sin,
                } => {
                    let close = |value: Fixed, expected: f64| {
                        (to_f64(value) - expected).abs() < 0.000_000_1
                    };
                    assert!(close(step_cos, angle.to_radians().cos()), "{angle}");
                    assert!(close(step_sin, angle.to_radians().sin()), "{angle}");
                    assert!(close(reach_cos, (angle * 1.01).to_radians().cos()));
                    // Меньший косинус значит больший угол.
                    assert!(reach_cos < step_cos);
                }
            }
        }
    }
}
