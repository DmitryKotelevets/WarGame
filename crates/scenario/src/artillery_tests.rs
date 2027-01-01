//! Тест сценария с артиллерией: бой через стену и бой вблизи.
//!
//! Как и в `battle_tests.rs`, проверяется исход, а не хеш. Бой идёт
//! на образцовых параметрах из кода, правка `data/game.txt` его не меняет.
//!
//! В модуле только тесты, в программу он не попадает.

use crate::determinism::load;
use crate::run::build_world;
use sim::event::WorldEvent;
use sim::fixed::Fixed;
use sim::straight_way::is_straight_way_clear;
use sim::unit::UnitId;

#[test]
fn howitzer_wins_over_the_wall_and_loses_to_infantry_nearby() {
    let (mut scenario, map) = load("artillery.txt");
    // Сцены поставлены не под один удачный сид.
    for seed in 1..=10 {
        scenario.seed = seed;
        let mut world = build_world(&scenario, map.clone());
        let ids: Vec<UnitId> = world.units.iter().map(|unit| unit.id).collect();
        let first_post = world.units.get(ids[0]).expect("создан").position;
        let target = world.units.get(ids[1]).expect("создан").position;
        assert!(
            !is_straight_way_clear(&map, first_post, target),
            "между гаубицей и целью стоит стена"
        );

        let mut shots_of_second = 0;
        let mut most_wrecks = 0;
        for _ in 0..scenario.ticks {
            world.step();
            most_wrecks = most_wrecks.max(world.wrecks.len());
            for event in &world.events {
                if let WorldEvent::Shot(shot) = event
                    && shot.shooter == ids[4]
                {
                    shots_of_second += 1;
                    let distance = (shot.to - shot.from).length();
                    assert!(distance >= Fixed::from_int(25), "{distance:?}");
                }
            }
        }

        // Сцена 1: цели за стеной убиты, гаубица цела и на месте.
        let howitzer = world.units.get(ids[0]).expect("в неё никто не стрелял");
        assert_eq!(howitzer.health, 150, "сид {seed}");
        assert_eq!(howitzer.position, first_post, "сид {seed}");
        for id in &ids[1..4] {
            assert!(world.units.get(*id).is_none(), "сид {seed}: жив {id:?}");
        }

        // Сцена 2: по дальним гаубица стреляла, но вблизи погибла.
        assert!(shots_of_second > 0, "сид {seed}");
        assert!(world.units.get(ids[4]).is_none(), "сид {seed}");
        assert_eq!(most_wrecks, 1, "сид {seed}");
    }
}
