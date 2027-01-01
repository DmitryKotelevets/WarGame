//! Прогон сценария без окна.
//!
//! Строит мир по сценарию и карте, делает заданное число шагов и возвращает хеш
//! того, что получилось. Ни окна, ни времени здесь нет: шаги идут подряд
//! так быстро, как считает процессор. Один и тот же сценарий обязан дать
//! один и тот же хеш на любой машине; на этом стоят тест детерминизма
//! и проверка реплеев.
//!
//! Карту прогон получает готовой: файл из строки `map` сценария читает
//! `files.rs`, а тесты передают карту, собранную в памяти.
//!
//! Мир меняется только так, как это разрешено любому внешнему коду:
//! юниты создаются до первого шага, приказы идут через
//! `World::schedule_command`.

use crate::parse::{Scenario, ScenarioAction};
use sim::command::Command;
use sim::game_data::GameData;
use sim::hash::WorldHash;
use sim::invariants::check_invariants;
use sim::map::Map;
use sim::tick::Tick;
use sim::unit::UnitId;
use sim::world::World;
use std::collections::BTreeMap;

/// Чем закончился прогон.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RunSummary {
    /// Тик мира после прогона: равен числу сделанных шагов.
    pub tick: Tick,
    /// Сколько юнитов осталось в мире.
    pub unit_count: usize,
    pub hash: WorldHash,
}

/// Строит мир в начале сценария: тик 0, юниты на местах, все приказы
/// в очереди. Шагов не делает.
///
/// Этой функцией пользуются и прогон целиком (`run_scenario`),
/// и MCP-сервер, который шагает по просьбе агента: мир у обоих обязан
/// начинаться одинаково, иначе их хеши разошлись бы.
///
/// Поле `scenario.map_path` здесь не читается: какую карту передали,
/// на той мир и строится. Карта передаётся во владение (без `&`):
/// мир забирает её себе.
pub fn build_world(scenario: &Scenario, map: Map) -> World {
    let mut game_data = if scenario.has_armor {
        GameData::reference_with_armor()
    } else {
        GameData::reference()
    };
    if scenario.has_squads {
        game_data.use_squads();
    }
    let mut world = World::with_data(scenario.seed, map, game_data);

    // Идентификаторы в порядке строк `unit`: номер юнита из сценария
    // это ключ в `unit_ids`.
    let mut unit_ids = BTreeMap::new();
    for (number, unit) in scenario.units.iter().enumerate() {
        let id = world.create_unit(unit.position, unit.kind, unit.side);
        unit_ids.insert(number, id);
    }

    // Все приказы ставятся в очередь заранее, до первого шага. Что номер
    // юнита существует, уже проверил `parse_scenario`; для сценария,
    // собранного в обход него, `command_of` даст панику.
    for order in &scenario.orders {
        let command = command_of(&order.action, &unit_ids);
        world.schedule_command(order.tick, command);
    }

    world
}

/// Приказ сценария в команду симуляции: номера юнитов заменяются
/// настоящими идентификаторами из `unit_ids`.
///
/// Общая для сценария и MCP-сервера. У сценария номер это место строки
/// `unit`, у сервера номер ячейки живого юнита, поэтому номера могут идти
/// с пропусками, и здесь `BTreeMap`, а не список. Что все номера в ней
/// есть, проверяет вызывающий; недостающий номер это паника.
pub fn command_of(action: &ScenarioAction, unit_ids: &BTreeMap<usize, UnitId>) -> Command {
    match action {
        ScenarioAction::Move { unit, target } => Command::MoveTo {
            unit: unit_ids[unit],
            target: *target,
        },
        ScenarioAction::MoveGroup { units, target } => Command::MoveGroup {
            units: ids_of(units, unit_ids),
            target: *target,
        },
        ScenarioAction::Attack { units, target } => Command::Attack {
            units: ids_of(units, unit_ids),
            target: unit_ids[target],
        },
        ScenarioAction::AttackMove { units, target } => Command::AttackMove {
            units: ids_of(units, unit_ids),
            target: *target,
        },
        ScenarioAction::SetStance { units, stance } => Command::SetStance {
            units: ids_of(units, unit_ids),
            stance: *stance,
        },
        ScenarioAction::Face { units, direction } => Command::Face {
            units: ids_of(units, unit_ids),
            direction: *direction,
        },
        ScenarioAction::Spawn {
            position,
            kind,
            side,
        } => Command::SpawnUnit {
            kind: *kind,
            side: *side,
            position: *position,
        },
    }
}

/// Номера юнитов в настоящие идентификаторы, в том же порядке.
fn ids_of(numbers: &[usize], unit_ids: &BTreeMap<usize, UnitId>) -> Vec<UnitId> {
    let mut ids = Vec::new();
    for number in numbers {
        ids.push(unit_ids[number]);
    }
    ids
}

/// Прогоняет сценарий от начала до конца на карте `map`.
///
/// Поле `scenario.map_path` здесь не читается: какую карту передали,
/// на той прогон и идёт.
pub fn run_scenario(scenario: &Scenario, map: &Map) -> RunSummary {
    // Копия карты: мир забирает карту во владение, а вызывающему она ещё
    // нужна (запись реплея и тест детерминизма прогоняют сценарий дважды).
    let mut world = build_world(scenario, map.clone());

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
    use crate::parse::{ScenarioOrder, ScenarioUnit, parse_scenario};
    use sim::map::CellCoord;
    use sim::unit::{Side, UnitKind};
    use sim::vec2::Vec2Fixed;

    /// Ровная карта 64 на 64, как `maps/flat_64.txt`: на ней посчитан
    /// эталонный хеш `sim`.
    fn flat_map() -> Map {
        Map::new(64, 64)
    }

    /// Сценарий, равный тесту `reference_hash_with_commands` из `sim`.
    fn reference_scenario() -> Scenario {
        Scenario {
            seed: 2026,
            ticks: 10,
            map_path: "maps/flat_64.txt".to_string(),
            has_armor: false,
            has_squads: false,
            units: vec![
                ScenarioUnit {
                    position: Vec2Fixed::from_ints(3, 4),
                    kind: UnitKind::Infantry,
                    side: Side::First,
                },
                ScenarioUnit {
                    position: Vec2Fixed::from_ints(-5, 6),
                    kind: UnitKind::Infantry,
                    side: Side::First,
                },
            ],
            orders: vec![
                ScenarioOrder {
                    tick: Tick::from_raw(2),
                    action: ScenarioAction::Move {
                        unit: 0,
                        target: Vec2Fixed::from_ints(10, -20),
                    },
                },
                ScenarioOrder {
                    tick: Tick::from_raw(100),
                    action: ScenarioAction::Move {
                        unit: 1,
                        target: Vec2Fixed::from_ints(-30, 40),
                    },
                },
            ],
        }
    }

    #[test]
    fn built_world_stands_at_tick_zero_with_units_and_queued_moves() {
        let world = build_world(&reference_scenario(), flat_map());
        assert_eq!(world.tick, Tick::ZERO);
        // Юниты стоят там, где их назвал сценарий, в порядке строк `unit`.
        let positions: Vec<Vec2Fixed> = world.units.iter().map(|unit| unit.position).collect();
        assert_eq!(
            positions,
            vec![Vec2Fixed::from_ints(3, 4), Vec2Fixed::from_ints(-5, 6)]
        );
        // Оба приказа ждут своего тика.
        assert_eq!(world.commands.len(), 2);
    }

    /// Один юнит вида из слова `kind_word` (пустое слово: вид не назван)
    /// едет вбок от своего курса, чтобы поворот техники сказался.
    fn one_unit_scenario(kind_word: &str) -> Scenario {
        parse_scenario(&format!(
            "seed 7\nticks 60\nmap maps/flat_64.txt\nunit 10 10 {kind_word}\nat 0 move 0 10 30\n"
        ))
        .expect("сценарий правильный")
    }

    #[test]
    fn built_world_gives_each_unit_the_kind_of_its_line() {
        let scenario = parse_scenario(
            "seed 7\nticks 1\nmap maps/flat_64.txt\nunit 10 10 vehicle\nunit 20 10\nunit 30 10 infantry\n",
        )
        .expect("сценарий правильный");
        let world = build_world(&scenario, flat_map());

        let kinds: Vec<UnitKind> = world.units.iter().map(|unit| unit.kind).collect();
        assert_eq!(
            kinds,
            vec![UnitKind::Vehicle, UnitKind::Infantry, UnitKind::Infantry]
        );
        // Новый юнит любого вида смотрит на восток и стоит.
        for unit in world.units.iter() {
            assert_eq!(unit.heading, Vec2Fixed::from_ints(1, 0));
            assert_eq!(unit.speed, sim::fixed::Fixed::ZERO);
        }
    }

    #[test]
    fn vehicle_scenario_gives_the_hash_of_a_world_built_by_hand() {
        let mut world = World::new(7, flat_map());
        let vehicle = world
            .units
            .spawn_kind(Vec2Fixed::from_ints(10, 10), UnitKind::Vehicle);
        world.schedule_command(
            Tick::ZERO,
            Command::MoveTo {
                unit: vehicle,
                target: Vec2Fixed::from_ints(10, 30),
            },
        );
        for _ in 0..60 {
            world.step();
        }

        let vehicle_hash = run_scenario(&one_unit_scenario("vehicle"), &flat_map()).hash;
        assert_eq!(vehicle_hash, world.hash());
        // Проверка не пустая: тот же сценарий с пехотой даёт другой мир,
        // назван вид словом или нет.
        let infantry_hash = run_scenario(&one_unit_scenario("infantry"), &flat_map()).hash;
        assert_ne!(vehicle_hash, infantry_hash);
        assert_eq!(
            run_scenario(&one_unit_scenario(""), &flat_map()).hash,
            infantry_hash
        );
    }

    #[test]
    fn built_world_stepped_by_hand_gives_the_hash_of_the_run() {
        let scenario = reference_scenario();
        let mut world = build_world(&scenario, flat_map());
        for _ in 0..scenario.ticks {
            world.step();
        }
        assert_eq!(world.hash(), run_scenario(&scenario, &flat_map()).hash);
    }

    #[test]
    fn run_matches_the_reference_hash_of_sim() {
        // Число взято из `sim`, а не посчитано здесь: `tools` приходит
        // к тому же миру своим путём, через сценарий.
        let summary = run_scenario(&reference_scenario(), &flat_map());
        assert_eq!(summary.hash, WorldHash::from_raw(0xbf12_3d5b_4ef8_8c36));
    }

    #[test]
    fn summary_reports_tick_and_unit_count() {
        let summary = run_scenario(&reference_scenario(), &flat_map());
        assert_eq!(summary.tick, Tick::from_raw(10));
        assert_eq!(summary.unit_count, 2);
    }

    #[test]
    fn two_runs_give_the_same_hash() {
        let first = run_scenario(&reference_scenario(), &flat_map());
        let second = run_scenario(&reference_scenario(), &flat_map());
        assert_eq!(first, second);
        assert_ne!(first.hash, WorldHash::from_raw(0));
    }

    #[test]
    fn another_seed_gives_another_hash() {
        let mut other = reference_scenario();
        other.seed = 2027;
        assert_ne!(
            run_scenario(&other, &flat_map()).hash,
            run_scenario(&reference_scenario(), &flat_map()).hash
        );
    }

    #[test]
    fn armor_line_chooses_the_parameters_of_the_world() {
        let mut scenario = reference_scenario();
        let world = build_world(&scenario, flat_map());
        assert_eq!(world.game_data, GameData::reference());
        scenario.has_armor = true;
        let world = build_world(&scenario, flat_map());
        assert_eq!(world.game_data, GameData::reference_with_armor());
        assert_ne!(world.game_data, GameData::reference());
    }

    #[test]
    fn squads_line_works_with_and_without_the_armor() {
        let mut scenario = reference_scenario();
        scenario.has_squads = true;
        let mut expected = GameData::reference();
        expected.use_squads();
        let world = build_world(&scenario, flat_map());
        assert_eq!(world.game_data, expected);

        scenario.has_armor = true;
        let mut expected = GameData::reference_with_armor();
        expected.use_squads();
        let world = build_world(&scenario, flat_map());
        assert_eq!(world.game_data, expected);
        // Здоровье юнитов уже новое: они созданы целыми.
        for unit in world.units.iter() {
            let stats = world.game_data.unit_stats(unit.kind);
            assert_eq!(unit.health, stats.max_health);
        }
    }

    #[test]
    fn empty_scenario_gives_the_hash_of_a_new_world() {
        let scenario = Scenario {
            seed: 77,
            ticks: 0,
            map_path: "no_such_file.txt".to_string(),
            has_armor: false,
            has_squads: false,
            units: Vec::new(),
            orders: Vec::new(),
        };
        // Карта не ровная и не 64 на 64: в мир должна попасть именно она.
        let mut map = Map::new(5, 7);
        map.set_passable(CellCoord { x: 2, y: 3 }, false);
        let summary = run_scenario(&scenario, &map);
        assert_eq!(summary.hash, World::new(77, map.clone()).hash());
        assert_eq!(summary.tick, Tick::ZERO);
        assert_eq!(summary.unit_count, 0);
    }

    #[test]
    fn another_map_gives_another_hash() {
        let mut walled = flat_map();
        walled.set_passable(CellCoord { x: 10, y: 10 }, false);
        assert_ne!(
            run_scenario(&reference_scenario(), &walled).hash,
            run_scenario(&reference_scenario(), &flat_map()).hash
        );
        assert_ne!(
            run_scenario(&reference_scenario(), &Map::new(64, 63)).hash,
            run_scenario(&reference_scenario(), &flat_map()).hash
        );
    }

    #[test]
    fn flat_map_file_equals_a_new_map() {
        // На этом держатся прежние эталонные хеши: сценарии, которые
        // раньше шли на `Map::new(64, 64)`, теперь называют этот файл.
        let text = include_str!("../../../maps/flat_64.txt");
        let map = sim::map_text::parse_map(text).expect("файл карты из репозитория правильный");
        assert_eq!(map, flat_map());
    }

    #[test]
    fn move_after_the_end_of_the_run_stays_queued() {
        // Приказ на тик 100 при прогоне в 10 тиков не выполняется,
        // но остаётся в очереди и поэтому меняет хеш.
        let with_late_move = reference_scenario();
        let mut without = reference_scenario();
        without.orders.truncate(1);
        assert_ne!(
            run_scenario(&with_late_move, &flat_map()).hash,
            run_scenario(&without, &flat_map()).hash
        );
    }

    #[test]
    fn move_makes_the_unit_travel() {
        // Без приказов юниты стоят, с приказом первый едет: хеши разные.
        let mut standing = reference_scenario();
        standing.orders.clear();
        let mut moving = reference_scenario();
        moving.orders.truncate(1);
        assert_ne!(
            run_scenario(&moving, &flat_map()).hash,
            run_scenario(&standing, &flat_map()).hash
        );
    }

    #[test]
    fn scenario_file_from_the_repository_gives_the_reference_hash() {
        // `include_str!` вставляет текст файла в программу при сборке.
        let text = include_str!("../../../scenarios/two_units.txt");
        let scenario = parse_scenario(text).expect("файл сценария из репозитория правильный");
        assert_eq!(scenario, reference_scenario());
        let summary = run_scenario(&scenario, &flat_map());
        assert_eq!(summary.hash, WorldHash::from_raw(0xbf12_3d5b_4ef8_8c36));
    }

    /// Три юнита в ряд и приказы: одиночный, групповой, одиночный,
    /// все на тик 1.
    fn group_scenario() -> Scenario {
        parse_scenario(
            "seed 7\nticks 120\nmap maps/flat_64.txt\n\
             unit 10 10\nunit 13 10\nunit 16 10\n\
             at 1 move 0 5 5\n\
             at 1 group 40 30 2 0-1\n\
             at 1 move 2 6 6\n",
        )
        .expect("сценарий правильный")
    }

    #[test]
    fn group_order_is_queued_as_one_command_in_file_order() {
        let world = build_world(&group_scenario(), flat_map());
        let ids: Vec<sim::unit::UnitId> = world.units.iter().map(|unit| unit.id).collect();

        let mut commands = Vec::new();
        for scheduled in world.commands.scheduled() {
            assert_eq!(scheduled.tick, Tick::from_raw(1));
            // `clone`: тест сравнивает копию команды, очередь остаётся
            // у мира.
            commands.push(scheduled.command.clone());
        }
        assert_eq!(
            commands,
            vec![
                Command::MoveTo {
                    unit: ids[0],
                    target: Vec2Fixed::from_ints(5, 5),
                },
                // Юниты в порядке строки, диапазон раскрыт.
                Command::MoveGroup {
                    units: vec![ids[2], ids[0], ids[1]],
                    target: Vec2Fixed::from_ints(40, 30),
                },
                Command::MoveTo {
                    unit: ids[2],
                    target: Vec2Fixed::from_ints(6, 6),
                },
            ]
        );
    }

    #[test]
    fn group_scenario_gives_the_hash_of_a_world_built_by_hand() {
        let mut world = World::new(7, flat_map());
        let first = world.units.spawn(Vec2Fixed::from_ints(10, 10));
        let second = world.units.spawn(Vec2Fixed::from_ints(13, 10));
        let third = world.units.spawn(Vec2Fixed::from_ints(16, 10));
        let tick = Tick::from_raw(1);
        world.schedule_command(
            tick,
            Command::MoveTo {
                unit: first,
                target: Vec2Fixed::from_ints(5, 5),
            },
        );
        world.schedule_command(
            tick,
            Command::MoveGroup {
                units: vec![third, first, second],
                target: Vec2Fixed::from_ints(40, 30),
            },
        );
        world.schedule_command(
            tick,
            Command::MoveTo {
                unit: third,
                target: Vec2Fixed::from_ints(6, 6),
            },
        );
        for _ in 0..120 {
            world.step();
        }

        assert_eq!(
            run_scenario(&group_scenario(), &flat_map()).hash,
            world.hash()
        );
        // Проверка не пустая: групповой приказ применился, первый юнит
        // уехал от своей точки одиночного приказа.
        let moved = world.units.get(first).expect("юнит никто не удалял");
        assert_ne!(moved.position, Vec2Fixed::from_ints(5, 5));
    }

    /// Сценарий на ровной карте: один юнит с начала и строки `orders`.
    fn spawn_scenario(orders: &str) -> Scenario {
        let text = format!("seed 3\nticks 40\nmap maps/flat_64.txt\nunit 10 10\n{orders}");
        parse_scenario(&text).expect("сценарий правильный")
    }

    #[test]
    fn spawn_line_is_queued_as_a_spawn_command() {
        let scenario = spawn_scenario("at 5 spawn 30 20 vehicle\nat 5 spawn 40 20\n");
        let world = build_world(&scenario, flat_map());
        // До первого шага в мире только юнит из строки `unit`.
        assert_eq!(world.units.len(), 1);

        let mut queued = Vec::new();
        for scheduled in world.commands.scheduled() {
            queued.push((scheduled.tick.raw(), scheduled.command.clone()));
        }
        assert_eq!(
            queued,
            vec![
                (
                    5,
                    Command::SpawnUnit {
                        kind: UnitKind::Vehicle,
                        side: Side::First,
                        position: Vec2Fixed::from_ints(30, 20),
                    }
                ),
                (
                    5,
                    Command::SpawnUnit {
                        kind: UnitKind::Infantry,
                        side: Side::First,
                        position: Vec2Fixed::from_ints(40, 20),
                    }
                ),
            ]
        );
    }

    #[test]
    fn units_of_the_built_world_have_the_sides_of_the_scenario() {
        let scenario = parse_scenario(
            "seed 3\nticks 2\nmap maps/flat_64.txt\nunit 10 10 vehicle second\nunit 20 10\n\
             at 0 spawn 30 10 infantry second\n",
        )
        .expect("сценарий правильный");
        let mut world = build_world(&scenario, flat_map());
        world.step();

        let mut found = Vec::new();
        for unit in world.units.iter() {
            found.push((unit.side, unit.health));
        }
        assert_eq!(
            found,
            vec![(Side::Second, 300), (Side::First, 40), (Side::Second, 40)]
        );
    }

    #[test]
    fn run_ends_with_more_units_than_unit_lines() {
        let scenario = spawn_scenario("at 5 spawn 30 20 vehicle\nat 20 spawn 40 20\n");
        let summary = run_scenario(&scenario, &flat_map());
        assert_eq!(scenario.units.len(), 1);
        assert_eq!(summary.unit_count, 3);
    }

    #[test]
    fn spawn_into_a_wall_is_skipped_and_the_run_goes_on() {
        let mut map = flat_map();
        // Клетка (15, 10) это точки от 30 до 32 по x и от 20 до 22 по y.
        map.set_passable(CellCoord { x: 15, y: 10 }, false);
        let scenario = spawn_scenario("at 5 spawn 31 21 vehicle\nat 6 spawn 40 20\n");
        let summary = run_scenario(&scenario, &map);
        assert_eq!(summary.tick.raw(), 40);
        assert_eq!(summary.unit_count, 2);
    }

    #[test]
    fn spawn_scenario_gives_the_hash_of_a_world_built_by_hand() {
        let scenario = spawn_scenario("at 5 spawn 30 20 vehicle\n");

        let mut world = World::new(3, flat_map());
        world.units.spawn(Vec2Fixed::from_ints(10, 10));
        world.schedule_command(
            sim::tick::Tick::from_raw(5),
            Command::SpawnUnit {
                kind: UnitKind::Vehicle,
                side: Side::First,
                position: Vec2Fixed::from_ints(30, 20),
            },
        );
        for _ in 0..40 {
            world.step();
        }
        assert_eq!(run_scenario(&scenario, &flat_map()).hash, world.hash());
    }
}
