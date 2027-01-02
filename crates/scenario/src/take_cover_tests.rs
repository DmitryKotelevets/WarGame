//! Тест сценария, где отряды сами встают в укрытие.
//!
//! Как и в `battle_tests.rs`, проверяется исход, а не хеш.
//!
//! В модуле только тесты, в программу он не попадает.

use crate::determinism::load;
use crate::run::build_world;
use sim::cover::{Cover, unit_cover};
use sim::unit::UnitId;
use sim::vec2::Vec2Fixed;

#[test]
fn squads_take_the_wall_and_the_bushes() {
    let (scenario, map) = load("take_cover.txt");
    let mut world = build_world(&scenario, map);
    let ids: Vec<UnitId> = world.units.iter().map(|unit| unit.id).collect();
    for _ in 0..scenario.ticks {
        world.step();
    }

    let from_the_enemy = Vec2Fixed::from_ints(0, -1);
    // Отряд, где он встал и насколько укрыт.
    for (number, (x, y), cover) in [
        // Левому из группы до клеток 19 и 21 поровну: меньший номер.
        (0, (19, 33), Cover::Heavy),
        (1, (21, 33), Cover::Heavy),
        (2, (23, 33), Cover::Heavy),
        // Держит позицию.
        (3, (31, 29), Cover::None),
        // За высокой стеной стрелять не в кого.
        (5, (73, 29), Cover::None),
        (7, (123, 25), Cover::Light),
    ] {
        let unit = world.units.get(ids[number]).expect("никто не стреляет");
        // Клетки, а не точные места: соседи у стенки, вставая, сдвигают
        // друг друга на сантиметр.
        let expected = world.map.cell_at(Vec2Fixed::from_ints(x, y));
        assert_eq!(world.map.cell_at(unit.position), expected, "отряд {number}");
        assert_eq!(
            unit_cover(&world, unit, from_the_enemy),
            cover,
            "отряд {number}"
        );
    }
}
