//! Карты и миры для тестов. В программу модуль не попадает: в `lib.rs` он
//! подключён только для тестовой сборки.
//!
//! Рисунок карты в тесте нагляднее, чем список вызовов `set_passable`.
//! Такие же функции есть внутри тестов `pathfinding.rs`
//! и `path_smoothing.rs`; общий модуль появился на третьем повторении.

use crate::fixed::Fixed;
use crate::map::{CellCoord, Map};
use crate::map_text::parse_map;
use crate::world::World;

/// Карта по рисунку: строки сверху вниз, как в файле карты (верхняя
/// строка это наибольший y). `.` проходимо, `#` препятствие.
pub fn map_from(rows: &[&str]) -> Map {
    let text = format!(
        "size {} {}\ncells\n{}\n",
        rows[0].len(),
        rows.len(),
        rows.join("\n")
    );
    parse_map(&text).expect("рисунок карты в тесте правильный")
}

/// Случайная карта для `proptest`: размеры не больше 12 и список из 144
/// чисел от 0 до 9, по числу на клетку; меньше 3 значит стена, то есть
/// стен около 30%.
pub fn random_map(size_x: u32, size_y: u32, walls: &[u8]) -> Map {
    let mut map = Map::new(size_x, size_y);
    for y in 0..size_y {
        for x in 0..size_x {
            let wall = walls[(y * 12 + x) as usize] < 3;
            map.set_passable(CellCoord { x, y }, !wall);
        }
    }
    map
}

/// Даёт всем юнитам мира, нынешним и будущим, огромный запас здоровья:
/// для тестов, которые проверяют не гибель, а то, что юниты делают
/// под долгим огнём.
pub fn make_tough(world: &mut World) {
    let health = 1_000_000;
    world.game_data.infantry.max_health = health;
    world.game_data.vehicle.max_health = health;
    world.game_data.artillery.max_health = health;
    for unit in world.units.iter_mut() {
        unit.health = health;
    }
}

/// Отключает погоню без приказа (`pursuit.rs`): для тестов о других
/// правилах, где стоящие должны оставаться на своих местах.
pub fn disable_chase(world: &mut World) {
    world.game_data.defensive_chase = Fixed::ZERO;
    world.game_data.aggressive_chase = Fixed::ZERO;
}
