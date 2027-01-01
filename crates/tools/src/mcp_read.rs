//! Инструменты MCP-сервера, которые читают мир.
//!
//! Пять взглядов на загруженный мир: общий дамп, один юнит подробно,
//! рисунок карты, хеш и события последних тиков. Мир они не меняют, поэтому состояние сервера
//! получают неизменяемой ссылкой.
//!
//! Своей логики чтения здесь нет: текст собирают функции `sim`
//! (`world_dump`, `unit_dump`, `map_picture`), которые проверены тестами
//! в самом `sim`. Здесь только проверка аргументов, поиск юнита, отбор
//! событий из журнала сервера и ответ «мир не загружен».

use crate::mcp::ServerState;
use crate::mcp_tools::NO_WORLD;
use serde_json::Value;
use sim::event::WorldEvent;
use sim::world::World;
use sim::world_dump::event_text;

/// Инструмент `world_state`: весь мир текстом.
pub fn world_state(state: &ServerState) -> Result<String, String> {
    let world = loaded_world(state)?;
    // Дамп кончается переводом строки; в ответе инструмента он лишний.
    Ok(sim::world_dump::world_dump(world).trim_end().to_string())
}

/// Инструмент `unit_state`: один юнит подробно.
///
/// Юнит называется номером ячейки `index`: это число после слова `unit`
/// в ответе `world_state`. Поколение не спрашивается: в ячейке живёт
/// не больше одного юнита, и его поколение названо в ответе.
pub fn unit_state(state: &ServerState, arguments: &Value) -> Result<String, String> {
    let world = loaded_world(state)?;

    // `as_u64` даёт число, только если в JSON стоит целое без знака.
    let index = match arguments.get("index").and_then(Value::as_u64) {
        Some(index) => index,
        None => return Err("'index' must be a whole number, 0 or greater".to_string()),
    };

    // Хранилище ищет по полному идентификатору, с поколением, а здесь
    // известен только номер ячейки: проходим по живым юнитам.
    for unit in world.units.iter() {
        if u64::from(unit.id.index) == index {
            return Ok(sim::world_dump::unit_dump(world, unit)
                .trim_end()
                .to_string());
        }
    }
    Err(format!(
        "no unit with index {index}; world_state lists the units"
    ))
}

/// Инструмент `map_picture`: карта символами с юнитами на ней.
pub fn map_picture(state: &ServerState) -> Result<String, String> {
    let world = loaded_world(state)?;
    let picture = sim::map_picture::map_picture(&world.map, &world.units, &world.wrecks);
    // Первая строка та же, что печатает `tools map`.
    Ok(format!(
        "map {} x {} cells\n{}",
        world.map.size_x(),
        world.map.size_y(),
        picture.trim_end()
    ))
}

/// Инструмент `hash`: тик и хеш мира.
pub fn hash(state: &ServerState) -> Result<String, String> {
    let world = loaded_world(state)?;
    Ok(format!("tick {}\nhash {}", world.tick.raw(), world.hash()))
}

/// Сколько событий самое большее перечисляет один ответ `events`: ответ
/// читает агент, и список на тысячи строк ему только мешает.
pub const MAX_EVENT_LINES: usize = 200;

/// Инструмент `events`: выстрелы, попадания и гибель за последние тики.
///
/// Итог в первой строке считает все события этих тиков, даже если
/// в список попали не все.
pub fn events(state: &ServerState, arguments: &Value) -> Result<String, String> {
    let world = loaded_world(state)?;
    let ticks = match arguments.get("ticks").and_then(Value::as_u64) {
        Some(ticks) if ticks >= 1 => ticks,
        Some(_) | None => return Err("'ticks' must be a whole number, 1 or greater".to_string()),
    };

    // Тик мира это номер следующего шага, последний сделанный на один
    // меньше. На тике 0 шагов ещё не было.
    let next_tick = u64::from(world.tick.raw());
    if next_tick == 0 {
        return Ok("no ticks have been stepped yet".to_string());
    }
    // Просят больше, чем прошло: `saturating_sub` останавливается на нуле,
    // и ответ охватывает весь прогон. Это видно по первой строке.
    let first_tick = next_tick.saturating_sub(ticks);

    let mut shots = 0;
    let mut hits = 0;
    let mut deaths = 0;
    let mut lines = Vec::new();
    for logged in &state.event_log {
        if u64::from(logged.tick.raw()) < first_tick {
            continue;
        }
        match logged.event {
            WorldEvent::Shot(_) => shots += 1,
            WorldEvent::Hit(_) => hits += 1,
            // В итоге не считаются: в списке ниже эти строки есть.
            WorldEvent::Exploded(_) | WorldEvent::ModuleBroken(_) => {}
            WorldEvent::Died(_) => deaths += 1,
        }
        lines.push(format!(
            "\n  tick {}: {}",
            logged.tick.raw(),
            event_text(&logged.event)
        ));
    }

    let mut text = format!(
        "ticks {first_tick} to {}: shots {shots}, hits {hits}, died {deaths}",
        next_tick - 1
    );
    let skipped = lines.len().saturating_sub(MAX_EVENT_LINES);
    if skipped > 0 {
        text.push_str(&format!("\n  {skipped} earlier events are not listed"));
    }
    for line in &lines[skipped..] {
        text.push_str(line);
    }
    Ok(text)
}

/// Загруженный мир или неудача «мир не загружен».
fn loaded_world(state: &ServerState) -> Result<&World, String> {
    match &state.world {
        Some(world) => Ok(world),
        None => Err(NO_WORLD.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp_tools::{advance, load_scenario};
    use serde_json::json;
    use std::path::Path;

    /// Сервер с загруженным сценарием, продвинутым на `ticks` тиков.
    fn state_with(scenario_path: &str, ticks: u64) -> ServerState {
        let mut state = ServerState::new();
        state.root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        load_scenario(&mut state, &json!({ "path": scenario_path }))
            .expect("сценарий из репозитория загружается");
        if ticks > 0 {
            advance(&mut state, &json!({ "ticks": ticks })).expect("шаги сделаны");
        }
        state
    }

    fn world_of(state: &ServerState) -> &World {
        state.world.as_ref().expect("мир загружен")
    }

    #[test]
    fn without_a_world_every_tool_fails_the_same_way() {
        let state = ServerState::new();
        let expected = Err("no world loaded: call load_scenario or load_replay first".to_string());
        assert_eq!(world_state(&state), expected);
        assert_eq!(unit_state(&state, &json!({ "index": 0 })), expected);
        assert_eq!(map_picture(&state), expected);
        assert_eq!(hash(&state), expected);
    }

    #[test]
    fn world_state_is_the_dump_of_sim() {
        let state = state_with("scenarios/two_units.txt", 10);
        let text = world_state(&state).expect("мир загружен");
        // Тот же текст, что даёт `sim`, без перевода строки в конце.
        let dump = sim::world_dump::world_dump(world_of(&state));
        assert_eq!(text, dump.trim_end());
        assert!(
            text.starts_with(&format!(
                "sim v{}, tick 10\nhash 72a5a796533adb76\n",
                sim::SIM_VERSION
            )),
            "{text}"
        );
        assert!(
            text.contains("\nunits 2\n  unit 0 gen 0: infantry at "),
            "{text}"
        );
    }

    #[test]
    fn hash_names_the_tick_and_the_hash() {
        let state = state_with("scenarios/two_units.txt", 10);
        assert_eq!(
            hash(&state),
            Ok("tick 10\nhash 72a5a796533adb76".to_string())
        );
    }

    #[test]
    fn unit_state_finds_the_unit_by_its_index() {
        let state = state_with("scenarios/two_units.txt", 0);
        let world = world_of(&state);
        let units: Vec<&sim::unit::Unit> = world.units.iter().collect();

        let first = unit_state(&state, &json!({ "index": 0 })).expect("юнит 0 есть");
        assert_eq!(
            first,
            sim::world_dump::unit_dump(world, units[0]).trim_end()
        );
        assert!(
            first.starts_with("unit 0 gen 0\nkind infantry\nposition (3.0000, 4.0000), "),
            "{first}"
        );

        let second = unit_state(&state, &json!({ "index": 1 })).expect("юнит 1 есть");
        assert!(
            second.starts_with("unit 1 gen 0\nkind infantry\nposition (-5.0000, 6.0000), "),
            "{second}"
        );
    }

    #[test]
    fn unit_state_rejects_a_bad_or_unknown_index() {
        let state = state_with("scenarios/two_units.txt", 0);

        assert_eq!(
            unit_state(&state, &json!({ "index": 2 })),
            Err("no unit with index 2; world_state lists the units".to_string())
        );

        let expected = Err("'index' must be a whole number, 0 or greater".to_string());
        let bad_arguments = [
            json!({ "index": -1 }),
            json!({ "index": 0.5 }),
            json!({ "index": "0" }),
            json!({ "index": null }),
            json!({}),
        ];
        for arguments in &bad_arguments {
            assert_eq!(
                unit_state(&state, arguments),
                expected,
                "аргументы: {arguments}"
            );
        }
    }

    #[test]
    fn map_picture_shows_walls_and_units() {
        // На этой карте есть стены, а юниты стоят внутри карты.
        let state = state_with("scenarios/on_example_map.txt", 0);
        let world = world_of(&state);
        let text = map_picture(&state).expect("мир загружен");

        let picture = sim::map_picture::map_picture(&world.map, &world.units, &world.wrecks);
        assert_eq!(
            text,
            format!(
                "map {} x {} cells\n{}",
                world.map.size_x(),
                world.map.size_y(),
                picture.trim_end()
            )
        );
        assert!(text.starts_with("map 16 x 8 cells\n"), "{text}");
        assert!(text.contains('#'), "{text}");
        assert!(text.contains('u'), "{text}");
    }

    fn events_of(state: &ServerState, ticks: u64) -> String {
        events(state, &json!({ "ticks": ticks })).expect("мир загружен")
    }

    #[test]
    fn events_of_the_whole_battle_are_all_there() {
        let mut state = state_with("scenarios/battle.txt", 2700);
        let text = events_of(&state, 2700);
        assert!(
            text.starts_with("ticks 0 to 2699: shots 73, hits 42, died 14\n  tick 117: unit "),
            "{text}"
        );
        // Первая строка итог, дальше по строке на событие.
        assert_eq!(text.lines().count(), 1 + 73 + 42 + 14);

        // Журнал не зависит от того, какими порциями шёл прогон.
        load_scenario(&mut state, &json!({ "path": "scenarios/battle.txt" }))
            .expect("сценарий загружается");
        for _ in 0..27 {
            advance(&mut state, &json!({ "ticks": 100 })).expect("шаги сделаны");
        }
        assert_eq!(events_of(&state, 2700), text);
    }

    #[test]
    fn events_cover_exactly_the_last_ticks() {
        // Первый выстрел боя на тике 117: после 118 шагов он последний.
        let mut state = state_with("scenarios/battle.txt", 118);
        assert!(events_of(&state, 1).starts_with("ticks 117 to 117: shots "));
        assert!(events_of(&state, 1).contains("\n  tick 117: unit "));

        advance(&mut state, &json!({ "ticks": 1 })).expect("шаг сделан");
        assert!(!events_of(&state, 1).contains("tick 117:"));
        assert!(events_of(&state, 2).contains("\n  tick 117: unit "));
        // Просят больше, чем прошло: ответ обо всём, что есть.
        assert!(events_of(&state, 5000).starts_with("ticks 0 to 118: "));
    }

    #[test]
    fn long_event_list_keeps_the_latest_lines_and_says_so() {
        let mut state = state_with("scenarios/battle.txt", 2700);
        // Весь бой дважды: 258 событий, больше предела.
        let copy = state.event_log.clone();
        state.event_log.extend(copy);
        let last = events_of(&state, 2700);
        let lines: Vec<&str> = last.lines().collect();
        assert_eq!(lines[0], "ticks 0 to 2699: shots 146, hits 84, died 28");
        assert_eq!(lines[1], "  58 earlier events are not listed");
        assert_eq!(lines.len(), 2 + MAX_EVENT_LINES);
        assert!(lines[lines.len() - 1].starts_with("  tick 623: "), "{last}");
    }

    #[test]
    fn loading_a_world_clears_the_event_log() {
        let mut state = state_with("scenarios/battle.txt", 300);
        assert!(!state.event_log.is_empty());
        // Неудачная загрузка оставляет и мир, и журнал.
        load_scenario(&mut state, &json!({ "path": "scenarios/none.txt" })).expect_err("файла нет");
        assert!(!state.event_log.is_empty());

        load_scenario(&mut state, &json!({ "path": "scenarios/battle.txt" }))
            .expect("сценарий загружается");
        assert_eq!(events_of(&state, 10), "no ticks have been stepped yet");
        advance(&mut state, &json!({ "ticks": 5 })).expect("шаги сделаны");
        assert_eq!(
            events_of(&state, 10),
            "ticks 0 to 4: shots 0, hits 0, died 0"
        );
    }

    #[test]
    fn events_reject_bad_arguments_and_a_missing_world() {
        assert_eq!(
            events(&ServerState::new(), &json!({ "ticks": 5 })),
            Err(NO_WORLD.to_string())
        );
        let state = state_with("scenarios/two_units.txt", 5);
        for arguments in [
            json!({ "ticks": 0 }),
            json!({ "ticks": -1 }),
            json!({ "ticks": "5" }),
            json!({}),
        ] {
            assert_eq!(
                events(&state, &arguments),
                Err("'ticks' must be a whole number, 1 or greater".to_string()),
                "аргументы: {arguments}"
            );
        }
    }

    #[test]
    fn reading_does_not_change_the_world() {
        let state = state_with("scenarios/on_example_map.txt", 5);
        let hash_before = world_of(&state).hash();

        world_state(&state).expect("мир загружен");
        unit_state(&state, &json!({ "index": 0 })).expect("юнит 0 есть");
        map_picture(&state).expect("мир загружен");
        hash(&state).expect("мир загружен");

        assert_eq!(world_of(&state).hash(), hash_before);
        assert_eq!(world_of(&state).tick.raw(), 5);
    }
}
