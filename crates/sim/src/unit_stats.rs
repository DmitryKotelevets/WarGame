//! Параметры видов юнитов: скорость, разгон, поворот.
//!
//! Пока это числа в коде, по одному набору на вид (`UnitKind`). Файлы
//! данных придут в шаге 7.1, и эта функция станет чтением из них.
//!
//! Пехота поворачивает мгновенно и набирает полную скорость за один тик:
//! она едет так же, как ехал любой юнит до появления видов. Техника
//! разгоняется секунду и поворачивает на 90° в секунду.
//!
//! Максимальная скорость у обоих видов пока одна. Избегание
//! (`avoidance.rs`) на это рассчитывает: попутного соседа оно помехой
//! не считает, потому что догнать его нельзя.

use crate::fixed::Fixed;
use crate::unit::UnitKind;

/// Как юнит меняет курс.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Turning {
    /// Мгновенно: курс сразу равен желаемому направлению.
    Instant,
    /// На постоянный угол за тик. Угол записан своими косинусом
    /// и синусом: поворот вектора считается через них, а самого угла
    /// и тригонометрии в `Fixed` нет.
    PerTick {
        /// Косинус угла, при котором курс уже считается дошедшим
        /// до цели. Угол чуть больше шага поворота, чтобы округление
        /// не оставляло хвост в долю градуса.
        reach_cos: Fixed,
        /// Косинус и синус шага поворота.
        step_cos: Fixed,
        step_sin: Fixed,
    },
}

/// Параметры вида.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct UnitStats {
    /// Наибольшая скорость, единиц мира за тик.
    pub max_speed: Fixed,
    /// На сколько скорость растёт за тик при разгоне.
    pub acceleration: Fixed,
    pub turning: Turning,
}

/// Параметры юнита вида `kind`.
pub fn unit_stats(kind: UnitKind) -> UnitStats {
    match kind {
        UnitKind::Infantry => UnitStats {
            // 1/4 за тик это 7,5 единицы в секунду.
            max_speed: Fixed::from_ratio(1, 4),
            // Разгон равен скорости: полная скорость с первого тика.
            acceleration: Fixed::from_ratio(1, 4),
            turning: Turning::Instant,
        },
        UnitKind::Vehicle => UnitStats {
            max_speed: Fixed::from_ratio(1, 4),
            // 1/120 за тик: до 1/4 за 30 тиков, то есть за секунду.
            acceleration: Fixed::from_ratio(1, 120),
            // Шаг 3° за тик, 90° в секунду: cos 3° = 0,998630,
            // sin 3° = 0,052336. Порог «дошёл» это cos 3,03° = 0,9986.
            turning: Turning::PerTick {
                reach_cos: Fixed::from_ratio(9986, 10_000),
                step_cos: Fixed::from_ratio(998_630, 1_000_000),
                step_sin: Fixed::from_ratio(52_336, 1_000_000),
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn infantry_reaches_full_speed_in_one_tick_and_turns_instantly() {
        let stats = unit_stats(UnitKind::Infantry);
        assert_eq!(stats.acceleration, stats.max_speed);
        assert_eq!(stats.turning, Turning::Instant);
    }

    #[test]
    fn vehicle_reaches_full_speed_in_thirty_ticks() {
        let stats = unit_stats(UnitKind::Vehicle);
        let mut speed = Fixed::ZERO;
        let mut ticks = 0;
        while speed < stats.max_speed {
            speed = speed + stats.acceleration;
            ticks += 1;
        }
        // 1/120 в `Fixed` чуть меньше настоящей дроби (округление
        // к нулю), поэтому тридцатый шаг может недобрать последнюю долю.
        assert!(ticks == 30 || ticks == 31, "тиков: {ticks}");
    }

    #[test]
    fn turn_step_is_a_rotation_and_the_reach_angle_is_a_bit_wider() {
        match unit_stats(UnitKind::Vehicle).turning {
            Turning::Instant => panic!("техника поворачивает постепенно"),
            Turning::PerTick {
                reach_cos,
                step_cos,
                step_sin,
            } => {
                // У поворота cos² + sin² = 1; дроби записаны с шестью
                // знаками, отсюда допуск.
                let sum = step_cos * step_cos + step_sin * step_sin;
                assert!((sum - Fixed::ONE).abs() < Fixed::from_ratio(1, 100_000));
                // Меньший косинус значит больший угол.
                assert!(reach_cos < step_cos);
            }
        }
    }
}
