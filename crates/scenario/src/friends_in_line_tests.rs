//! Тест сценария об огне возле своих: через своего не стреляют, а по приказу
//! из-за его спины выезжают.
//!
//! Как и в `battle_tests.rs`, проверяется исход, а не хеш.
//!
//! В модуле только тесты, в программу он не попадает.

use crate::determinism::load;
use crate::run::build_world;
use sim::event::WorldEvent;
use sim::unit::UnitId;

#[test]
fn rear_tank_comes_out_by_order_and_the_howitzer_waits_for_its_friend() {
    let (mut scenario, map) = load("friends_in_line.txt");
    // Сцены поставлены не под один удачный сид.
    for seed in 1..=10 {
        scenario.seed = seed;
        let mut world = build_world(&scenario, map.clone());
        let ids: Vec<UnitId> = world.units.iter().map(|unit| unit.id).collect();
        let places: Vec<_> = world.units.iter().map(|unit| unit.position).collect();

        // Выстрелы по номеру юнита и тик первого из них.
        let mut shots = vec![0; ids.len()];
        let mut first_shot = vec![None; ids.len()];
        for tick in 0..scenario.ticks {
            world.step();
            for event in &world.events {
                let shot = match event {
                    WorldEvent::Shot(shot) => shot,
                    WorldEvent::Hit(hit) => {
                        assert_ne!(hit.target, ids[7], "сид {seed}: ранен свой");
                        continue;
                    }
                    WorldEvent::Exploded(_) | WorldEvent::ModuleBroken(_) | WorldEvent::Died(_) => {
                        continue;
                    }
                };
                for (number, id) in ids.iter().enumerate() {
                    if shot.shooter == *id {
                        shots[number] += 1;
                        first_shot[number] = first_shot[number].or(Some(tick));
                    }
                }
            }
        }

        // Сцена 1: стреляют оба, задний для этого сошёл с места.
        assert!(shots[0] > 3 && shots[1] > 3, "сид {seed}: {shots:?}");
        let rear = world.units.get(ids[0]).expect("в него не стреляют");
        assert_ne!(rear.position, places[0], "сид {seed}");
        // Сцена 2: задний молчит и стоит.
        assert!(shots[3] == 0 && shots[4] > 3, "сид {seed}: {shots:?}");
        let rear = world.units.get(ids[3]).expect("в него не стреляют");
        assert_eq!(rear.position, places[3], "сид {seed}");
        for number in [2, 5] {
            assert!(world.units.get(ids[number]).is_some(), "сид {seed}: убит");
        }
        // Сцена 3: первый выстрел после отъезда своего, враг убит.
        assert!(first_shot[6] > Some(300), "сид {seed}: {first_shot:?}");
        assert!(world.units.get(ids[8]).is_none(), "сид {seed}");
    }
}
