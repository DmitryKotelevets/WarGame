//! Тест сценария с низкой стенкой: огонь идёт поверх, ход в обход.
//!
//! Как и в `battle_tests.rs`, проверяется исход, а не хеш.
//!
//! В модуле только тесты, в программу он не попадает.

use crate::determinism::load;
use crate::run::build_world;
use sim::event::WorldEvent;
use sim::map::CellObject;
use sim::unit::UnitId;
use sim::vec2::Vec2Fixed;

#[test]
fn fire_goes_over_the_low_wall_and_the_squad_goes_through_the_bushes() {
    let (mut scenario, map) = load("low_wall.txt");
    // Сцены поставлены не под один удачный сид.
    for seed in 1..=10 {
        scenario.seed = seed;
        let mut world = build_world(&scenario, map.clone());
        let ids: Vec<UnitId> = world.units.iter().map(|unit| unit.id).collect();

        // Сколько раз выстрелил каждый из пяти отрядов.
        let mut shots = [0; 5];
        let mut was_in_the_bushes = false;
        for _ in 0..scenario.ticks {
            world.step();
            for event in &world.events {
                let shot = match event {
                    WorldEvent::Shot(shot) => shot,
                    WorldEvent::Hit(_)
                    | WorldEvent::Exploded(_)
                    | WorldEvent::ModuleBroken(_)
                    | WorldEvent::Died(_) => continue,
                };
                for (number, id) in ids.iter().enumerate() {
                    if shot.shooter == *id {
                        shots[number] += 1;
                    }
                }
            }
            let walker = world.units.get(ids[4]).expect("в него не стреляют");
            let cell = map.cell_at(walker.position).expect("отряд на карте");
            match map.object(cell) {
                CellObject::None => {}
                CellObject::Bushes => was_in_the_bushes = true,
                CellObject::LowWall => panic!("сид {seed}: отряд в стенке"),
            }
        }

        // Сцена 1: стреляли оба, и кто-то победил.
        assert!(shots[0] > 0 && shots[1] > 0, "сид {seed}: {shots:?}");
        let survivors = [ids[0], ids[1]]
            .iter()
            .filter(|id| world.units.get(**id).is_some())
            .count();
        assert!(survivors < 2, "сид {seed}");
        // Сцена 2: через высокую стену ни одного выстрела.
        assert_eq!((shots[2], shots[3]), (0, 0), "сид {seed}");
        // Сцена 3: прошёл через кусты и дошёл.
        assert!(was_in_the_bushes, "сид {seed}");
        let walker = world.units.get(ids[4]).expect("в него не стреляют");
        assert_eq!(walker.position, Vec2Fixed::from_ints(123, 57), "сид {seed}");
    }
}
