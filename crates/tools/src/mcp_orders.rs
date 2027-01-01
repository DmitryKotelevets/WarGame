//! Инструмент MCP-сервера `give_orders`: приказы юнитам посреди прогона.
//!
//! Приказы приходят текстом, теми же строками `at`, что в файле сценария,
//! и разбирает их тот же код (`scenario::parse`). Второго языка приказов
//! нет, и ход боя, найденный агентом, переносится в сценарий копированием.
//!
//! Мир меняется так же, как у игрока: через `World::schedule_command`.
//! Приказывать можно обеим сторонам, потому что это отладка, а не игра.
//!
//! Симуляция молча пропускает приказ, который нельзя выполнить: юнита
//! уже нет, цель своя, точка создания в стене. Для игры это правильно,
//! но агент решил бы, что приказ отдан. Поэтому всё, что видно заранее,
//! проверяется здесь, и плохая строка отклоняет весь вызов: половина
//! приказов в очереди хуже, чем ни одного.

use crate::mcp::ServerState;
use crate::mcp_tools::NO_WORLD;
use scenario::parse::{ScenarioAction, ScenarioOrder, parse_orders};
use scenario::run::command_of;
use serde_json::Value;
use sim::command::Command;
use sim::unit::UnitId;
use sim::vec2::Vec2Fixed;
use sim::world::World;
use std::collections::BTreeMap;

/// Инструмент `give_orders`: ставит приказы в очередь мира. Шагов не делает.
pub fn give_orders(state: &mut ServerState, arguments: &Value) -> Result<String, String> {
    let text = match arguments.get("orders").and_then(Value::as_str) {
        Some(text) => text,
        None => return Err("'orders' must be a string".to_string()),
    };
    let world = match &mut state.world {
        Some(world) => world,
        None => return Err(NO_WORLD.to_string()),
    };
    let orders = parse_orders(text)?;
    if orders.is_empty() {
        return Err("no orders given".to_string());
    }

    // Номер юнита это номер ячейки, как в `world_state`. Полный
    // идентификатор берётся сейчас: если юнит погибнет до тика приказа,
    // новый юнит в той же ячейке этот приказ не получит.
    let mut unit_ids = BTreeMap::new();
    for unit in world.units.iter() {
        let index = match usize::try_from(unit.id.index) {
            Ok(index) => index,
            Err(_) => panic!("give_orders: unit index does not fit in usize"),
        };
        unit_ids.insert(index, unit.id);
    }

    // Сначала проверяются все строки, и только потом меняется мир.
    let mut commands = Vec::new();
    for (line_number, order) in &orders {
        match checked_command(world, order, &unit_ids) {
            Ok(command) => commands.push((order.tick, command)),
            Err(reason) => return Err(format!("line {line_number}: {reason}")),
        }
    }
    for (tick, command) in commands {
        world.schedule_command(tick, command);
    }

    let mut reply = format!(
        "queued {} orders, world tick {}",
        orders.len(),
        world.tick.raw()
    );
    // Прогон с новым приказом это уже не прогон из реплея: его хеш
    // разойдётся с записанным, и ошибки в этом нет.
    if let Some(check) = state.replay_check.take()
        && check.tick > world.tick
    {
        reply.push_str("\nthe run no longer follows the replay: its hash will not be checked");
    }
    Ok(reply)
}

/// Команда по приказу или причина, по которой приказ отклонён.
fn checked_command(
    world: &World,
    order: &ScenarioOrder,
    unit_ids: &BTreeMap<usize, UnitId>,
) -> Result<Command, String> {
    // Команда на прошедший тик это паника в `schedule_command`.
    if order.tick < world.tick {
        return Err(format!(
            "tick {} has already passed, world tick is {}",
            order.tick.raw(),
            world.tick.raw()
        ));
    }

    let mut missing: Vec<String> = Vec::new();
    for number in unit_numbers(&order.action) {
        if !unit_ids.contains_key(&number) {
            missing.push(number.to_string());
        }
    }
    if !missing.is_empty() {
        return Err(format!(
            "no unit with index {}; world_state lists the units",
            missing.join(", ")
        ));
    }

    match &order.action {
        ScenarioAction::Attack { units, target } => {
            check_target_is_enemy(world, units, *target, unit_ids)?;
        }
        ScenarioAction::Spawn {
            position,
            kind: _,
            side: _,
        } => check_spawn_point(world, *position)?,
        ScenarioAction::Move { .. }
        | ScenarioAction::MoveGroup { .. }
        | ScenarioAction::AttackMove { .. }
        | ScenarioAction::SetStance { .. }
        | ScenarioAction::Face { .. } => {
            // Кроме юнитов, у этих приказов проверять нечего.
        }
    }

    Ok(command_of(&order.action, unit_ids))
}

/// Номера всех юнитов, которых называет приказ, вместе с целью атаки.
fn unit_numbers(action: &ScenarioAction) -> Vec<usize> {
    match action {
        ScenarioAction::Move { unit, target: _ } => vec![*unit],
        ScenarioAction::MoveGroup { units, target: _ }
        | ScenarioAction::AttackMove { units, target: _ }
        | ScenarioAction::SetStance { units, stance: _ }
        | ScenarioAction::Face {
            units,
            direction: _,
        } => units.clone(),
        ScenarioAction::Attack { units, target } => {
            let mut numbers = units.clone();
            numbers.push(*target);
            numbers
        }
        ScenarioAction::Spawn { .. } => Vec::new(),
    }
}

/// Ошибка, если кому-то из `units` приказано атаковать своего или себя.
/// Что все номера живы, уже проверено.
fn check_target_is_enemy(
    world: &World,
    units: &[usize],
    target: usize,
    unit_ids: &BTreeMap<usize, UnitId>,
) -> Result<(), String> {
    let target_side = world.units.get(unit_ids[&target]).map(|unit| unit.side);
    for number in units {
        let side = world.units.get(unit_ids[number]).map(|unit| unit.side);
        if side == target_side {
            return Err(format!(
                "unit {number} and its target {target} are on the same side"
            ));
        }
    }
    Ok(())
}

/// Ошибка, если в этой точке юнит не появится. Правило то же, что
/// в `sim::spawn`. Проверяется карта на сейчас: до тика приказа клетку
/// может закрыть остов, и тогда симуляция пропустит команду.
fn check_spawn_point(world: &World, position: Vec2Fixed) -> Result<(), String> {
    match world.map.cell_at(position) {
        None => Err("cannot spawn: the point is outside the map".to_string()),
        Some(cell) if !world.map.is_passable(cell) => {
            Err("cannot spawn: the cell is blocked".to_string())
        }
        Some(_) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::ReplayCheck;
    use crate::mcp_tools::{advance, load_scenario};
    use scenario::parse::parse_scenario;
    use scenario::run::build_world;
    use serde_json::json;
    use sim::hash::WorldHash;
    use sim::map::{CellCoord, Map};
    use sim::stance::Stance;
    use sim::tick::Tick;
    use sim::unit::{Side, UnitKind, UnitState};
    use std::path::Path;

    /// Два своих, машина и враг: достаточно для всех видов приказов.
    const SMALL_SCENARIO: &str = "seed 7\nticks 200\nmap maps/flat_64.txt\n\
                                  unit 10 10 infantry first\n\
                                  unit 14 10 infantry first\n\
                                  unit 20 10 vehicle first\n\
                                  unit 100 100 infantry second\n";

    /// Сервер с миром по тексту сценария на ровной карте 64 на 64,
    /// как `maps/flat_64.txt`.
    fn state_of(scenario_text: &str) -> ServerState {
        let scenario = parse_scenario(scenario_text).expect("сценарий правильный");
        let mut state = ServerState::new();
        state.world = Some(build_world(&scenario, Map::new(64, 64)));
        state
    }

    fn world_of(state: &ServerState) -> &World {
        state.world.as_ref().expect("мир загружен")
    }

    fn world_hash(state: &ServerState) -> WorldHash {
        world_of(state).hash()
    }

    fn order(state: &mut ServerState, orders: &str) -> Result<String, String> {
        give_orders(state, &json!({ "orders": orders }))
    }

    fn step(state: &mut ServerState, ticks: u32) {
        advance(state, &json!({ "ticks": ticks })).expect("шаги сделаны");
    }

    /// Приказ отклонён с этим текстом, а мир остался прежним.
    fn assert_refused(state: &mut ServerState, orders: &str, expected: &str) {
        let hash_before = world_hash(state);
        assert_eq!(
            order(state, orders),
            Err(expected.to_string()),
            "приказы: {orders}"
        );
        assert_eq!(world_hash(state), hash_before, "приказы: {orders}");
    }

    #[test]
    fn battle_ordered_through_the_server_gives_the_hash_of_the_scenario() {
        let text = include_str!("../../../scenarios/battle.txt");
        let mut without_orders = String::new();
        let mut orders = String::new();
        for line in text.lines() {
            let place = if line.starts_with("at ") {
                &mut orders
            } else {
                &mut without_orders
            };
            place.push_str(line);
            place.push('\n');
        }
        assert_eq!(orders.lines().count(), 2);

        let mut state = state_of(&without_orders);
        order(&mut state, &orders).expect("приказы правильные");
        step(&mut state, 2700);
        // Эталон `battle.txt` из `scenario/src/determinism.rs`.
        assert_eq!(
            world_hash(&state),
            WorldHash::from_raw(0x8065_207c_1a67_f09f)
        );
    }

    #[test]
    fn order_given_midway_gives_the_hash_of_the_scenario_with_it() {
        let line = "at 100 attack_move 90 90 0-2";
        let mut planned = state_of(&format!("{SMALL_SCENARIO}{line}\n"));
        step(&mut planned, 200);

        let mut ordered = state_of(SMALL_SCENARIO);
        step(&mut ordered, 100);
        order(&mut ordered, line).expect("приказ правильный");
        step(&mut ordered, 100);
        assert_eq!(world_hash(&ordered), world_hash(&planned));

        // Проверка не пустая: без приказа мир другой.
        let mut idle = state_of(SMALL_SCENARIO);
        step(&mut idle, 200);
        assert_ne!(world_hash(&idle), world_hash(&planned));
    }

    #[test]
    fn every_kind_of_order_becomes_its_command() {
        let mut state = state_of(SMALL_SCENARIO);
        let text = order(
            &mut state,
            "at 1 move 0 30 31\n\
             # комментарий и пустая строка пропускаются\n\
             \n\
             at 2 group 40 41 0-2\n\
             at 3 attack 3 0 2\n\
             at 4 attack_move 50 51 1\n\
             at 5 stance hold_fire 0-1\n\
             at 6 spawn 60 61 vehicle second\n\
             at 7 face 0 -1 1-2\n",
        );
        assert_eq!(text, Ok("queued 7 orders, world tick 0".to_string()));

        let world = world_of(&state);
        let ids: Vec<UnitId> = world.units.iter().map(|unit| unit.id).collect();
        let expected = [
            Command::MoveTo {
                unit: ids[0],
                target: Vec2Fixed::from_ints(30, 31),
            },
            Command::MoveGroup {
                units: vec![ids[0], ids[1], ids[2]],
                target: Vec2Fixed::from_ints(40, 41),
            },
            Command::Attack {
                units: vec![ids[0], ids[2]],
                target: ids[3],
            },
            Command::AttackMove {
                units: vec![ids[1]],
                target: Vec2Fixed::from_ints(50, 51),
            },
            Command::SetStance {
                units: vec![ids[0], ids[1]],
                stance: Stance::HoldFire,
            },
            Command::SpawnUnit {
                kind: UnitKind::Vehicle,
                side: Side::Second,
                position: Vec2Fixed::from_ints(60, 61),
            },
            Command::Face {
                units: vec![ids[1], ids[2]],
                direction: Vec2Fixed::from_ints(0, -1),
            },
        ];
        let scheduled = world.commands.scheduled();
        assert_eq!(scheduled.len(), expected.len());
        for (index, command) in expected.iter().enumerate() {
            assert_eq!(&scheduled[index].command, command);
            // Приказы стоят на тиках 1, 2, ... 7.
            let tick = u32::try_from(index + 1).expect("число маленькое");
            assert_eq!(scheduled[index].tick, Tick::from_raw(tick));
        }
    }

    #[test]
    fn refused_orders_name_the_reason_and_leave_the_world_alone() {
        let mut state = state_of(SMALL_SCENARIO);
        step(&mut state, 10);

        assert_refused(
            &mut state,
            "at 9 move 0 30 30",
            "line 1: tick 9 has already passed, world tick is 10",
        );
        assert_refused(
            &mut state,
            "at 10 group 30 30 0-5",
            "line 1: no unit with index 4, 5; world_state lists the units",
        );
        assert_refused(
            &mut state,
            "at 10 attack 7 0",
            "line 1: no unit with index 7; world_state lists the units",
        );
        assert_refused(
            &mut state,
            "at 10 attack 1 0 3",
            "line 1: unit 0 and its target 1 are on the same side",
        );
        assert_refused(
            &mut state,
            "at 10 spawn 1000 5",
            "line 1: cannot spawn: the point is outside the map",
        );
        // Две строки правильные, плохая только последняя.
        assert_refused(
            &mut state,
            "at 10 move 0 30 30\nat 10 move 1 30 30\nat 10 fly 2 30 30",
            "line 3: expected 'at <tick> move <unit> <x> <y>'",
        );
        assert_refused(
            &mut state,
            "unit 5 5",
            "line 1: expected an order starting with 'at', found 'unit'",
        );
        assert_refused(&mut state, "  \n# пусто\n", "no orders given");
        assert!(world_of(&state).commands.is_empty());

        let message = give_orders(&mut state, &json!({ "orders": 5 }));
        assert_eq!(message, Err("'orders' must be a string".to_string()));
    }

    #[test]
    fn spawn_in_a_wall_is_refused() {
        let mut map = Map::new(64, 64);
        // Клетка 2 на 2 метра: точка (10, 10) лежит в клетке (5, 5).
        map.set_passable(CellCoord { x: 5, y: 5 }, false);
        let mut state = ServerState::new();
        state.world = Some(World::new(1, map));
        assert_refused(
            &mut state,
            "at 0 spawn 10 10",
            "line 1: cannot spawn: the cell is blocked",
        );
        order(&mut state, "at 0 spawn 14 10").expect("соседняя клетка свободна");
    }

    #[test]
    fn orders_without_a_world_fail() {
        let mut state = ServerState::new();
        assert_eq!(
            order(&mut state, "at 0 move 0 1 1"),
            Err(NO_WORLD.to_string())
        );
    }

    #[test]
    fn order_of_a_dead_unit_does_not_go_to_the_new_one_in_its_slot() {
        let mut state = state_of(SMALL_SCENARIO);
        order(&mut state, "at 5 move 0 60 60").expect("юнит 0 жив");

        let world = state.world.as_mut().expect("мир загружен");
        let old = world.units.iter().next().expect("юнит 0").id;
        world.units.mark_for_removal(old);
        world.step();
        let new = world.create_unit(
            Vec2Fixed::from_ints(10, 10),
            UnitKind::Infantry,
            Side::First,
        );
        assert_eq!(new.index, old.index, "новый юнит в той же ячейке");
        step(&mut state, 60);

        let unit = world_of(&state).units.get(new).expect("новый юнит жив");
        assert_eq!(unit.position, Vec2Fixed::from_ints(10, 10));
        assert!(matches!(unit.state, UnitState::Standing { .. }));
    }

    #[test]
    fn order_cancels_the_replay_check_and_a_refused_one_does_not() {
        let mut state = ServerState::new();
        state.root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        load_scenario(&mut state, &json!({ "path": "scenarios/two_units.txt" }))
            .expect("сценарий из репозитория загружается");
        let check = ReplayCheck {
            tick: Tick::from_raw(10),
            hash: WorldHash::from_raw(0xf7b1_1bd0_5a14_f921),
        };
        state.replay_check = Some(check);

        order(&mut state, "at 0 move 9 1 1").expect_err("юнита 9 нет");
        assert_eq!(state.replay_check, Some(check));

        assert_eq!(
            order(&mut state, "at 0 move 0 1 1"),
            Ok("queued 1 orders, world tick 0\n\
                the run no longer follows the replay: its hash will not be checked"
                .to_string())
        );
        assert_eq!(state.replay_check, None);
        let text = advance(&mut state, &json!({ "ticks": 10 })).expect("шаги сделаны");
        assert!(!text.contains("replay"), "{text}");
    }
}
