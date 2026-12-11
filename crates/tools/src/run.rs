//! Прогон сценария без окна.
//!
//! Строит мир по сценарию, делает заданное число шагов и возвращает хеш
//! того, что получилось. Ни окна, ни времени здесь нет: шаги идут подряд
//! так быстро, как считает процессор. Один и тот же сценарий обязан дать
//! один и тот же хеш на любой машине; на этом стоят тест детерминизма
//! и проверка реплеев.
//!
//! Мир меняется только так, как это разрешено любому внешнему коду:
//! юниты создаются до первого шага, приказы идут через
//! `World::schedule_command`.

use crate::scenario::Scenario;
use sim::command::Command;
use sim::hash::WorldHash;
use sim::invariants::check_invariants;
use sim::map::Map;
use sim::tick::Tick;
use sim::world::World;

/// Чем закончился прогон.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RunSummary {
    /// Тик мира после прогона: равен числу сделанных шагов.
    pub tick: Tick,
    /// Сколько юнитов осталось в мире.
    pub unit_count: usize,
    pub hash: WorldHash,
}

/// Сторона карты прогона в клетках. Заглушка: сценарий пока не умеет
/// называть карту, поэтому каждый прогон идёт на ровной карте этого
/// размера (128 на 128 м). Строка `map` в сценарии это шаг 4.4.
const STUB_MAP_SIZE: u32 = 64;

/// Прогоняет сценарий от начала до конца.
pub fn run_scenario(scenario: &Scenario) -> RunSummary {
    let map = Map::new(STUB_MAP_SIZE, STUB_MAP_SIZE);
    let mut world = World::new(scenario.seed, map);

    // Идентификаторы в порядке строк `unit`: номер юнита из сценария
    // это индекс в этом списке.
    let mut unit_ids = Vec::new();
    for position in &scenario.units {
        unit_ids.push(world.units.spawn(*position));
    }

    // Все приказы ставятся в очередь заранее, до первого шага. Что номер
    // юнита существует, уже проверил `parse_scenario`; для сценария,
    // собранного в обход него, индексация ниже даст панику.
    for scenario_move in &scenario.moves {
        let command = Command::MoveTo {
            unit: unit_ids[scenario_move.unit],
            target: scenario_move.target,
        };
        world.schedule_command(scenario_move.tick, command);
    }

    for _ in 0..scenario.ticks {
        world.step();
    }

    // В отладочной сборке `step()` проверяет мир сам после каждого шага.
    // В выпускной он этого не делает, поэтому здесь одна проверка в конце:
    // хеш испорченного мира печатать нельзя.
    check_invariants(&world);

    RunSummary {
        tick: world.tick,
        unit_count: world.units.len(),
        hash: world.hash(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::{ScenarioMove, parse_scenario};
    use sim::map::Map;
    use sim::vec2::Vec2Fixed;
    use sim::world::World;

    /// Сценарий, равный тесту `reference_hash_with_commands` из `sim`.
    fn reference_scenario() -> Scenario {
        Scenario {
            seed: 2026,
            ticks: 10,
            units: vec![Vec2Fixed::from_ints(3, 4), Vec2Fixed::from_ints(-5, 6)],
            moves: vec![
                ScenarioMove {
                    tick: Tick::from_raw(2),
                    unit: 0,
                    target: Vec2Fixed::from_ints(10, -20),
                },
                ScenarioMove {
                    tick: Tick::from_raw(100),
                    unit: 1,
                    target: Vec2Fixed::from_ints(-30, 40),
                },
            ],
        }
    }

    #[test]
    fn run_matches_the_reference_hash_of_sim() {
        // Число взято из `sim`, а не посчитано здесь: `tools` приходит
        // к тому же миру своим путём, через сценарий.
        let summary = run_scenario(&reference_scenario());
        assert_eq!(summary.hash, WorldHash::from_raw(0x272f_351e_c5f6_db8d));
    }

    #[test]
    fn summary_reports_tick_and_unit_count() {
        let summary = run_scenario(&reference_scenario());
        assert_eq!(summary.tick, Tick::from_raw(10));
        assert_eq!(summary.unit_count, 2);
    }

    #[test]
    fn two_runs_give_the_same_hash() {
        let first = run_scenario(&reference_scenario());
        let second = run_scenario(&reference_scenario());
        assert_eq!(first, second);
        assert_ne!(first.hash, WorldHash::from_raw(0));
    }

    #[test]
    fn another_seed_gives_another_hash() {
        let mut other = reference_scenario();
        other.seed = 2027;
        assert_ne!(
            run_scenario(&other).hash,
            run_scenario(&reference_scenario()).hash
        );
    }

    #[test]
    fn empty_scenario_gives_the_hash_of_a_new_world() {
        let scenario = Scenario {
            seed: 77,
            ticks: 0,
            units: Vec::new(),
            moves: Vec::new(),
        };
        let summary = run_scenario(&scenario);
        assert_eq!(
            summary.hash,
            World::new(77, Map::new(STUB_MAP_SIZE, STUB_MAP_SIZE)).hash()
        );
        assert_eq!(summary.tick, Tick::ZERO);
        assert_eq!(summary.unit_count, 0);
    }

    #[test]
    fn move_after_the_end_of_the_run_stays_queued() {
        // Приказ на тик 100 при прогоне в 10 тиков не выполняется,
        // но остаётся в очереди и поэтому меняет хеш.
        let with_late_move = reference_scenario();
        let mut without = reference_scenario();
        without.moves.truncate(1);
        assert_ne!(
            run_scenario(&with_late_move).hash,
            run_scenario(&without).hash
        );
    }

    #[test]
    fn move_makes_the_unit_travel() {
        // Без приказов юниты стоят, с приказом первый едет: хеши разные.
        let mut standing = reference_scenario();
        standing.moves.clear();
        let mut moving = reference_scenario();
        moving.moves.truncate(1);
        assert_ne!(run_scenario(&moving).hash, run_scenario(&standing).hash);
    }

    #[test]
    fn scenario_file_from_the_repository_gives_the_reference_hash() {
        // `include_str!` вставляет текст файла в программу при сборке.
        let text = include_str!("../../../scenarios/two_units.txt");
        let scenario = parse_scenario(text).expect("файл сценария из репозитория правильный");
        assert_eq!(scenario, reference_scenario());
        let summary = run_scenario(&scenario);
        assert_eq!(summary.hash, WorldHash::from_raw(0x272f_351e_c5f6_db8d));
    }
}
