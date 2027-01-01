//! Линия огня: не закрывает ли стена или остов врага от прямого выстрела.
//!
//! Линия это отрезок между центрами стрелка и цели: снаряд вылетает
//! из центра и целится в центр. Остов это непроходимая клетка карты
//! (`wreck.rs`), поэтому отдельного правила ему не нужно. Касание угла
//! стены закрывает линию, как закрывает и дорогу (`straight_way.rs`).
//! Низкая стенка и кусты линию не закрывают, где бы они ни стояли.
//!
//! Клетки самого стрелка и самой цели не считаются. Остов может появиться
//! прямо под живым юнитом, и тот, пока не выехал, был бы неуязвим.
//!
//! Навесному оружию линия не нужна: снаряд летит поверх.
//! Высота земли не учитывается. О своих на линии см. `friends_in_line.rs`.
//!
//! Здесь решается, стоит ли стрелять. Где гаснет уже летящий снаряд,
//! решает `shell.rs`: он летит с упреждением, чуть в стороне от этой линии.

use crate::game_data::WeaponStats;
use crate::map::Map;
use crate::straight_way::is_clear_between_ends;
use crate::vec2::Vec2Fixed;

/// Открыта ли линия для прямого выстрела из `from` в `to`.
pub fn is_line_of_fire_clear(map: &Map, from: Vec2Fixed, to: Vec2Fixed) -> bool {
    is_clear_between_ends(map, from, to, Map::is_open_to_fire)
}

/// Может ли оружие из точки `from` достать цель в `to`, если дальности
/// хватает: навесное может всегда, прямому нужна открытая линия.
pub fn can_fire_at(map: &Map, weapon: &WeaponStats, from: Vec2Fixed, to: Vec2Fixed) -> bool {
    weapon.lob.is_some() || is_line_of_fire_clear(map, from, to)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixed::Fixed;
    use crate::map::CellCoord;
    use crate::straight_way::is_straight_way_clear;
    use crate::test_maps::{map_from, random_map};
    use proptest::prelude::*;

    /// Точка с координатами в четвертях единицы; клетка это 8 четвертей.
    fn quarters(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::new(Fixed::from_ratio(x, 4), Fixed::from_ratio(y, 4))
    }

    #[test]
    fn wall_between_closes_the_line_and_a_wall_aside_does_not() {
        // Стена это x от 2 до 4 и y от 2 до 4.
        let map = map_from(&["...", ".#.", "..."]);
        assert!(!is_line_of_fire_clear(
            &map,
            quarters(4, 12),
            quarters(20, 12)
        ));
        assert!(is_line_of_fire_clear(&map, quarters(4, 4), quarters(20, 4)));
        // Ровно через угол (2, 4): касание закрывает.
        assert!(!is_line_of_fire_clear(
            &map,
            quarters(4, 12),
            quarters(12, 20)
        ));
    }

    #[test]
    fn closed_cells_of_the_shooter_and_the_target_do_not_count() {
        let map = map_from(&["#.#.."]);
        assert!(is_line_of_fire_clear(&map, quarters(4, 4), quarters(20, 4)));
        assert!(is_line_of_fire_clear(&map, quarters(20, 4), quarters(4, 4)));
        // Двое в одной закрытой клетке.
        assert!(is_line_of_fire_clear(&map, quarters(2, 4), quarters(5, 4)));
        // А между другими двумя та же клетка мешает.
        assert!(!is_line_of_fire_clear(
            &map,
            quarters(12, 4),
            quarters(30, 4)
        ));
    }

    proptest! {
        /// Кого вижу я, тот видит меня. Из открытых клеток ответ тот же,
        /// что у прямой дороги.
        #[test]
        fn line_is_the_same_both_ways_and_agrees_with_the_way(
            walls in prop::collection::vec(0u8..10, 144),
            from_x in 0i32..96, from_y in 0i32..96,
            to_x in 0i32..96, to_y in 0i32..96,
        ) {
            let mut map = random_map(12, 12, &walls);
            let (from, to) = (quarters(from_x, from_y), quarters(to_x, to_y));
            let there = is_line_of_fire_clear(&map, from, to);
            // Открытие клеток на концах ничего не меняет.
            for point in [from, to] {
                let cell: CellCoord = map.cell_at(point).expect("точка на карте");
                map.set_passable(cell, true);
            }
            prop_assert_eq!(there, is_straight_way_clear(&map, from, to));
            prop_assert_eq!(there, is_line_of_fire_clear(&map, to, from));
        }
    }
}
