//! Отряд: один юнит, в котором несколько бойцов.
//!
//! Для приказов, пути и столкновений отряд это обычный `Unit` с одним
//! кругом. Мест у отдельных бойцов в симуляции нет, их расставляет клиент.
//!
//! Сколько бойцов живо, нигде не хранится, а считается из здоровья отряда:
//! оно общее, и на каждого приходится равная доля. Храни мы ещё и число
//! живых, урон был бы обязан менять оба числа согласованно, а правка файла
//! параметров на ходу пересчитывать второе.
//!
//! От числа живых зависит и огневая мощь. Отряд стреляет одним оружием
//! на всех, и чем меньше бойцов, тем реже (`reload_ticks_of_unit`). Урон
//! выстрела при этом прежний: так пуля остаётся пулей, а броня и модули
//! считаются для неё как обычно. Потери считает `armor.rs`: прямое попадание
//! убивает не больше одного бойца, а взрыв ранит каждого.

use crate::game_data::GameData;
use crate::unit::Unit;
use crate::unit_stats::UnitStats;

/// Наибольший размер отряда. Бойцы должны поместиться в круг юнита
/// радиусом 1 м.
pub const MAX_SQUAD: u32 = 12;

/// Сколько бойцов живо в отряде вида `stats`, у которого осталось `health`.
/// `None`: это не отряд.
///
/// Округление вверх: раненый боец ещё жив. Поэтому раненый в отряде
/// не больше одного, а ноль бойцов бывает только при нуле здоровья.
/// И больше целого отряда живых не бывает: здоровье выше наибольшего
/// запрещает инвариант мира, но в тестах оно встречается.
pub fn soldiers_alive(stats: &UnitStats, health: u32) -> Option<u32> {
    let squad = stats.squad?;
    // В `u64`: здоровье из файла, умноженное на размер отряда, может
    // не поместиться в `u32`.
    let alive = (u64::from(health) * u64::from(squad)).div_ceil(u64::from(stats.max_health));
    match u32::try_from(alive) {
        Ok(alive) => Some(alive.min(squad)),
        Err(_) => Some(squad),
    }
}

/// Полная перезарядка этого юнита в тиках: сколько ждать до следующего
/// выстрела. У безоружного ноль.
///
/// `WeaponStats::reload_ticks` у отряда это время целого. Каждый боец
/// стреляет с одной и той же скоростью, поэтому вдвое меньше бойцов это
/// вдвое дольше между выстрелами.
pub fn reload_ticks_of_unit(game_data: &GameData, unit: &Unit) -> u32 {
    let full_squad_ticks = game_data.reload_ticks_of(unit.kind);
    let stats = game_data.unit_stats(unit.kind);
    let (alive, squad) = match (soldiers_alive(stats, unit.health), stats.squad) {
        // Убитый до конца тика ещё в мире, и о нём могут спросить. Стрелять
        // ему уже не придётся, а делить на ноль нельзя.
        (Some(0), Some(_)) => return full_squad_ticks,
        (Some(alive), Some(squad)) => (alive, squad),
        // Не отряд: от потери здоровья стрельба не меняется.
        (None, _) | (_, None) => return full_squad_ticks,
    };
    // Вверх: отряд с потерями не стреляет чаще, чем ему положено.
    let ticks = (u64::from(full_squad_ticks) * u64::from(squad)).div_ceil(u64::from(alive));
    match u32::try_from(ticks) {
        Ok(ticks) => ticks,
        Err(_) => panic!("reload_ticks_of_unit: {ticks} ticks do not fit in u32"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unit::UnitKind;
    use crate::unit_stats::reference_stats;
    use proptest::prelude::*;

    /// Вид с отрядом из `squad` бойцов и здоровьем `max_health` на всех.
    fn squad_of(squad: u32, max_health: u32) -> UnitStats {
        let mut stats = reference_stats(UnitKind::Infantry);
        stats.squad = Some(squad);
        stats.max_health = max_health;
        stats
    }

    #[test]
    fn soldiers_fall_one_by_one() {
        // Пятеро по 8 здоровья.
        let stats = squad_of(5, 40);
        for (health, alive) in [(40, 5), (33, 5), (32, 4), (9, 2), (8, 1), (1, 1), (0, 0)] {
            assert_eq!(
                soldiers_alive(&stats, health),
                Some(alive),
                "здоровье {health}"
            );
        }
    }

    #[test]
    fn vehicle_is_not_a_squad() {
        let stats = reference_stats(UnitKind::Vehicle);
        assert_eq!(soldiers_alive(&stats, 300), None);
    }

    #[test]
    fn huge_health_does_not_overflow() {
        let max_health = u32::MAX - u32::MAX % 12;
        let stats = squad_of(12, max_health);
        assert_eq!(soldiers_alive(&stats, max_health), Some(12));
    }

    #[test]
    fn health_above_the_maximum_adds_no_soldiers() {
        assert_eq!(soldiers_alive(&squad_of(1, 40), 61), Some(1));
        assert_eq!(soldiers_alive(&squad_of(5, 40), u32::MAX), Some(5));
    }

    proptest! {
        /// Живой отряд не пуст и не больше целого, а потеря здоровья бойцов
        /// не добавляет и за раз уносит столько, сколько положено по доле.
        #[test]
        fn alive_count_follows_the_health(
            squad in 1u32..=MAX_SQUAD, soldier_health in 1u32..100, health in 1u32..1200,
        ) {
            let max_health = squad * soldier_health;
            let health = health.min(max_health);
            let stats = squad_of(squad, max_health);
            let alive = soldiers_alive(&stats, health).expect("это отряд");
            prop_assert!(alive >= 1 && alive <= squad);
            // Без последнего бойца этого здоровья не набрать, а с ним хватает.
            prop_assert!((alive - 1) * soldier_health < health);
            prop_assert!(alive * soldier_health >= health);
            let after_hit = soldiers_alive(&stats, health - 1).expect("это отряд");
            prop_assert!(after_hit <= alive);
        }
    }
}
