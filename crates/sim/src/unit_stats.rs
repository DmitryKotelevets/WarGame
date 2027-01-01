//! Параметры вида юнитов: скорость, разгон, поворот, башня, вес, оружие, здоровье,
//! размер отряда.
//!
//! Здесь описано, какие параметры бывают, и записан один их набор,
//! **образцовый** (`reference_stats`). На образцовых числах стоят тесты,
//! сценарии и эталонные хеши. Числа самой игры лежат в файле
//! `data/game.txt`: их читает клиент, разбирает крейт `data`, а мир хранит
//! в `World::game_data`. Поэтому правка баланса не ломает тестов.
//!
//! Системы берут параметры только из мира (`GameData::unit_stats`).
//!
//! Образцовая пехота поворачивает мгновенно и набирает полную скорость
//! за один тик: она едет так же, как ехал любой юнит до появления видов.
//! Техника разгоняется секунду и поворачивает на 90° в секунду.
//!
//! Артиллерия медленнее и башни не имеет.
//!
//! Наибольшая скорость у пехоты и техники одна. Избегание (`avoidance.rs`)
//! на это рассчитывает: попутного соседа оно помехой не считает, потому
//! что догнать его нельзя. Файл позволяет задать разные скорости; тогда
//! быстрый юнит упрётся в медленного попутного и будет его толкать.

use crate::armor::Armor;
use crate::fixed::Fixed;
use crate::game_data::WeaponId;
use crate::unit::UnitKind;

/// Как поворачивается корпус или башня.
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
    /// Как поворачивается башня. `None`: башни нет, юнит целится корпусом
    /// (`turret.rs`).
    pub turret: Option<Turning>,
    /// Вес. Важно только отношение весов: наложение двух юнитов делится
    /// между ними обратно весам (`collision.rs`), лёгкий отъезжает дальше.
    pub weight: Fixed,
    /// Оружие из списка `GameData::weapons`. `None`: юнит безоружен.
    pub weapon: Option<WeaponId>,
    /// Здоровье целого юнита. Больше нуля.
    pub max_health: u32,
    /// Броня корпуса (`armor.rs`).
    pub armor: Armor,
    /// Сколько тиков экипаж чинит выбитый модуль (`modules.rs`). Больше
    /// нуля. `None`: модулей у вида нет.
    pub module_repair_ticks: Option<u32>,
    /// Сколько бойцов в целом отряде (`squad.rs`), от 1 до `MAX_SQUAD`.
    /// `max_health` делится на него нацело. `None`: это не отряд, а машина.
    pub squad: Option<u32>,
}

/// Поворот образцовой техники, и корпуса, и башни. Шаг 3° за тик, 90°
/// в секунду: cos 3° = 0,998630, sin 3° = 0,052336. Порог «дошёл» это
/// cos 3,03° = 0,9986.
fn ninety_degrees_per_second() -> Turning {
    Turning::PerTick {
        reach_cos: Fixed::from_ratio(9986, 10_000),
        step_cos: Fixed::from_ratio(998_630, 1_000_000),
        step_sin: Fixed::from_ratio(52_336, 1_000_000),
    }
}

/// Поворот образцовой артиллерии. Шаг 1,5° за тик: cos 1,5° = 0,999657,
/// sin 1,5° = 0,026177. Порог «дошёл» это cos 1,53° = 0,999643.
fn forty_five_degrees_per_second() -> Turning {
    Turning::PerTick {
        reach_cos: Fixed::from_ratio(999_643, 1_000_000),
        step_cos: Fixed::from_ratio(999_657, 1_000_000),
        step_sin: Fixed::from_ratio(26_177, 1_000_000),
    }
}

/// Образцовые параметры вида `kind`. Для тестов и для
/// `GameData::reference`; системам нужны параметры из мира.
pub fn reference_stats(kind: UnitKind) -> UnitStats {
    match kind {
        UnitKind::Infantry => UnitStats {
            // 1/4 за тик это 7,5 единицы в секунду.
            max_speed: Fixed::from_ratio(1, 4),
            // Разгон равен скорости: полная скорость с первого тика.
            acceleration: Fixed::from_ratio(1, 4),
            turning: Turning::Instant,
            turret: None,
            weight: Fixed::ONE,
            weapon: Some(WeaponId(0)),
            // Меньше урона пушки (60): одно попадание убивает.
            max_health: 40,
            armor: Armor::NONE,
            module_repair_ticks: None,
            // Отряд из одного, в отличие от игры: на одиночном пехотинце
            // стоят прежние тесты и сценарии.
            squad: Some(1),
        },
        UnitKind::Vehicle => UnitStats {
            max_speed: Fixed::from_ratio(1, 4),
            // 1/120 за тик: до 1/4 за 30 тиков, то есть за секунду.
            acceleration: Fixed::from_ratio(1, 120),
            turning: ninety_degrees_per_second(),
            // Не медленнее корпуса, в отличие от игры: так время до первого
            // выстрела в сценариях не зависит от того, чем юнит целится.
            turret: Some(ninety_degrees_per_second()),
            // В двадцать раз тяжелее пехоты: пехотинцу достаётся 20/21
            // наложения, машину он почти не сдвигает.
            weight: Fixed::from_int(20),
            weapon: Some(WeaponId(1)),
            // Пять попаданий пушки.
            max_health: 300,
            // Тоже без брони, в отличие от игры: прежние тесты и сценарии
            // проверяют другие правила, и броня сделала бы пехоту в них
            // бессильной. Модулей нет по той же причине.
            armor: Armor::NONE,
            module_repair_ticks: None,
            squad: None,
        },
        UnitKind::Artillery => UnitStats {
            // 6 м/с, медленнее остальных.
            max_speed: Fixed::from_ratio(1, 5),
            // 3 м/с за секунду: полная скорость за две секунды.
            acceleration: Fixed::from_ratio(1, 300),
            turning: forty_five_degrees_per_second(),
            turret: None,
            weight: Fixed::from_int(20),
            weapon: Some(WeaponId(2)),
            max_health: 150,
            // Броня и модули только в `GameData::reference_with_armor`.
            armor: Armor::NONE,
            module_repair_ticks: None,
            squad: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn infantry_reaches_full_speed_in_one_tick_and_turns_instantly() {
        let stats = reference_stats(UnitKind::Infantry);
        assert_eq!(stats.acceleration, stats.max_speed);
        assert_eq!(stats.turning, Turning::Instant);
    }

    #[test]
    fn vehicle_reaches_full_speed_in_thirty_ticks() {
        let stats = reference_stats(UnitKind::Vehicle);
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
        match reference_stats(UnitKind::Vehicle).turning {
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
