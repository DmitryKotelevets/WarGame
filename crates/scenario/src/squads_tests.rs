//! Тест сценария с отрядами: отряд против отрядов, танка и гаубицы.
//!
//! Как и в `battle_tests.rs`, проверяется исход, а не хеш. Бой идёт
//! на образцовых параметрах из кода, правка `data/game.txt` его не меняет.
//!
//! В модуле только тесты, в программу он не попадает.

use crate::determinism::load;
use crate::run::build_world;
use sim::event::WorldEvent;
use sim::unit::UnitId;

#[test]
fn squads_lose_soldiers_and_the_stronger_side_wins() {
    let (mut scenario, map) = load("squads.txt");
    // Сцены поставлены не под один удачный сид.
    for seed in 1..=10 {
        scenario.seed = seed;
        let mut world = build_world(&scenario, map.clone());
        let ids: Vec<UnitId> = world.units.iter().map(|unit| unit.id).collect();

        let mut tank_hits = 0;
        let mut blast_damages = Vec::new();
        for _ in 0..scenario.ticks {
            world.step();
            for event in &world.events {
                let hit = match event {
                    WorldEvent::Hit(hit) => hit,
                    WorldEvent::Shot(_)
                    | WorldEvent::Exploded(_)
                    | WorldEvent::ModuleBroken(_)
                    | WorldEvent::Died(_) => continue,
                };
                if hit.shooter == ids[3] {
                    assert_eq!(hit.target, ids[4], "сид {seed}");
                    tank_hits += 1;
                }
                if hit.shooter == ids[5] {
                    assert_eq!(hit.target, ids[6], "сид {seed}");
                    blast_damages.push(hit.strike.damage);
                }
            }
        }

        // Сцена 1: двое победили, и хотя бы один отряд жив.
        assert!(world.units.get(ids[2]).is_none(), "сид {seed}");
        assert!(
            world.units.get(ids[0]).is_some() || world.units.get(ids[1]).is_some(),
            "сид {seed}"
        );
        // Сцена 2: на пятерых ушло пять попаданий, танк цел.
        assert_eq!(tank_hits, 5, "сид {seed}");
        assert!(world.units.get(ids[4]).is_none(), "сид {seed}");
        let tank = world.units.get(ids[3]).expect("винтовка его не берёт");
        assert_eq!(tank.health, 300, "сид {seed}");
        // Сцена 3: первый же взрыв отнял больше, чем есть у одного бойца.
        assert!(blast_damages[0] > 40, "сид {seed}: {blast_damages:?}");
        assert!(world.units.get(ids[6]).is_none(), "сид {seed}");
    }
}
