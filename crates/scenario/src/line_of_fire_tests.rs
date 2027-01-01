//! Тест сценария о линии огня: стена останавливает танк, но не гаубицу.
//!
//! Как и в `battle_tests.rs`, проверяется исход, а не хеш. Первая сцена это
//! критерий готовности вехи 8.
//!
//! В модуле только тесты, в программу он не попадает.

use crate::determinism::load;
use crate::run::build_world;
use sim::event::WorldEvent;
use sim::line_of_fire::is_line_of_fire_clear;
use sim::unit::UnitId;

#[test]
fn wall_stops_the_tank_but_not_the_howitzer_and_the_tank_can_go_around() {
    let (mut scenario, map) = load("line_of_fire.txt");
    // Сцены поставлены не под один удачный сид.
    for seed in 1..=10 {
        scenario.seed = seed;
        let mut world = build_world(&scenario, map.clone());
        let ids: Vec<UnitId> = world.units.iter().map(|unit| unit.id).collect();
        let places: Vec<_> = world.units.iter().map(|unit| unit.position).collect();
        let range = world.game_data.weapons[1].range;
        for (shooter, target) in [(0, 2), (1, 2), (3, 4)] {
            let (from, to) = (places[shooter], places[target]);
            assert!(!is_line_of_fire_clear(&map, from, to), "между ними стена");
            assert!((to - from).length() < range, "пушке хватает дальности");
        }

        let mut howitzer_shots = 0;
        let mut attacker_shots = 0;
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
                assert_ne!(shot.shooter, ids[0], "сид {seed}: танк бьёт в стену");
                if shot.shooter == ids[1] {
                    howitzer_shots += 1;
                }
                if shot.shooter == ids[3] {
                    attacker_shots += 1;
                    assert!(is_line_of_fire_clear(&world.map, shot.from, shot.to));
                }
            }
        }

        // Сцена 1: врага убила гаубица, с места никто не сошёл.
        assert!(howitzer_shots > 0, "сид {seed}");
        assert!(world.units.get(ids[2]).is_none(), "сид {seed}");
        for number in [0, 1] {
            let unit = world.units.get(ids[number]).expect("в них не стреляют");
            assert_eq!(unit.position, places[number], "сид {seed}");
        }
        // Сцена 2: танк убил врага с другого места.
        assert!(attacker_shots > 0, "сид {seed}");
        assert!(world.units.get(ids[4]).is_none(), "сид {seed}");
        let attacker = world.units.get(ids[3]).expect("в него не стреляют");
        assert_ne!(attacker.position, places[3], "сид {seed}");
    }
}
