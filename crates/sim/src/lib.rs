//! Детерминированное ядро игры.
//!
//! Здесь живёт вся игровая логика: мир, юниты, движение, бой, поиск пути.
//! Крейт ничего не знает о графике, времени, файлах и сети. Единственный
//! вход: команды. Единственный выход: состояние мира и события.
//!
//! Правила, которые нельзя нарушать (подробно в CLAUDE.md):
//! - никаких чисел с плавающей точкой в логике;
//! - никакого обхода HashMap/HashSet (порядок не определён);
//! - случайность только через генератор с сидом из состояния мира.

// Арифметика на float запрещена линтером: результат может отличаться
// между процессорами, а это ломает реплеи и будущую сетевую игру.
#![deny(clippy::float_arithmetic)]

pub mod armor;
#[cfg(test)]
mod armor_tests;
#[cfg(test)]
mod artillery_tests;
pub mod attack;
pub mod avoidance;
pub mod blocked_stop;
#[cfg(test)]
mod body_and_walls_tests;
pub mod collision;
#[cfg(test)]
mod combat_tests;
pub mod command;
pub mod cover;
#[cfg(test)]
mod cover_tests;
pub mod damage;
#[cfg(test)]
mod death_tests;
pub mod enemy_hold;
pub mod event;
pub mod facing;
#[cfg(test)]
mod facing_tests;
#[cfg(test)]
mod fire_on_the_move_tests;
pub mod firing;
pub mod fixed;
pub mod fixed_sqrt;
pub mod formation;
pub mod friends_in_line;
#[cfg(test)]
mod friends_in_line_tests;
pub mod game_data;
pub mod group_request;
pub mod group_search;
pub mod hash;
pub mod invariants;
pub mod line_of_fire;
#[cfg(test)]
mod line_of_fire_tests;
pub mod lobbed;
#[cfg(test)]
mod lobbed_tests;
pub mod lost_point;
#[cfg(test)]
mod low_wall_tests;
pub mod map;
pub mod map_picture;
pub mod map_text;
pub mod modules;
#[cfg(test)]
mod modules_tests;
pub mod movement;
pub mod path_queue;
pub mod path_smoothing;
pub mod pathfinding;
pub mod place_path;
pub mod place_swap;
pub mod post_return;
pub mod pursuit;
#[cfg(test)]
mod pursuit_tests;
pub mod rng;
pub mod shell;
pub mod spatial_grid;
pub mod spawn;
pub mod squad;
#[cfg(test)]
mod squad_tests;
pub mod stance;
#[cfg(test)]
mod stance_tests;
pub mod step;
pub mod straight_way;
#[cfg(test)]
mod stuck_tests;
pub mod take_cover;
#[cfg(test)]
mod take_cover_tests;
pub mod target_choice;
pub mod threat;
#[cfg(test)]
mod threat_tests;
pub mod tick;
pub mod turning;
pub mod turret;
pub mod unit;
pub mod unit_path;
pub mod unit_stats;
pub mod unit_store;
pub mod vec2;
pub mod wall_push;
pub mod wide_way;
pub mod world;
pub mod world_dump;
pub mod wreck;
#[cfg(test)]
mod wreck_lifetime_tests;
#[cfg(test)]
mod wreck_tests;

/// Версия правил симуляции. Увеличивается при любом изменении логики,
/// после которого старые реплеи перестают сходиться.
pub const SIM_VERSION: u32 = 41;

/// Сколько раз в секунду продвигается симуляция.
pub const TICKS_PER_SECOND: u32 = 30;

// Карты и миры для тестов; в обычную сборку модуль не входит.
#[cfg(test)]
mod test_maps;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tick_rate_is_fixed() {
        assert_eq!(TICKS_PER_SECOND, 30);
    }
}
