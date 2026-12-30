//! Инструменты MCP-сервера, которые загружают и двигают мир.
//!
//! Каждый инструмент это функция от состояния сервера и аргументов
//! вызова. Она возвращает текст для агента: `Ok` при успехе, `Err` при
//! неудаче (нет файла, мир не загружен, плохой аргумент). Как текст
//! становится сообщением протокола, знает `mcp.rs`.
//!
//! Своей логики симуляции здесь нет. Мир строится той же функцией
//! `run::build_world`, что и при `tools run`, файлы читает `scenario::files`,
//! шаги делает `World::step`. Поэтому сценарий, пройденный через сервер,
//! обязан дать тот же хеш, что и прогон из терминала.
//!
//! Аргументы проверяются до того, как тронут мир: неудачный вызов
//! оставляет состояние сервера прежним.

use crate::mcp::{LoggedEvent, ReplayCheck, ServerState};
use scenario::files;
use scenario::parse::Scenario;
use scenario::replay::parse_replay;
use scenario::run::build_world;
use serde_json::Value;
use sim::invariants::check_invariants;
use sim::tick::Tick;

/// Сколько тиков можно пройти одним вызовом `advance`. Сервер
/// обслуживает запросы по одному и прервать долгий вызов не может,
/// поэтому опечатка в числе не должна подвесить его надолго.
/// 100 000 тиков это около 55 минут игры; число не измерено.
pub const MAX_ADVANCE_TICKS: u64 = 100_000;

/// Ответ инструмента, которому нужен мир, когда мира ещё нет. Один
/// текст на все такие инструменты, здесь и в `mcp_read.rs`.
pub const NO_WORLD: &str = "no world loaded: call load_scenario or load_replay first";

/// Инструмент `load_scenario`: мир в начале сценария.
///
/// Сценарий здесь только строит мир. Число `ticks` из файла лишь
/// сообщается в ответе: сколько шагать, решает агент.
pub fn load_scenario(state: &mut ServerState, arguments: &Value) -> Result<String, String> {
    let path = path_argument(arguments)?;
    // Путь считается от `state.root`, как и путь к карте внутри сценария.
    let full_path = state.root.join(path);
    // `to_string_lossy` делает из пути текст; символы, которые текстом
    // не являются, он заменил бы знаком вопроса.
    let scenario = files::load_scenario(&full_path.to_string_lossy())?;
    let map = files::load_scenario_map(&state.root, &scenario)?;

    // Состояние меняется только здесь, когда всё прочитано без ошибок:
    // неудачная загрузка оставляет прежний мир.
    state.world = Some(build_world(&scenario, map));
    state.replay_check = None;
    state.event_log.clear();

    Ok(format!(
        "loaded scenario '{path}'\n{}",
        scenario_summary(&scenario)
    ))
}

/// Инструмент `load_replay`: мир в начале реплея и обещанный хеш.
pub fn load_replay(state: &mut ServerState, arguments: &Value) -> Result<String, String> {
    let path = path_argument(arguments)?;
    let text = files::read_text(&state.root.join(path))?;
    load_replay_text(state, path, &text)
}

/// Вторая половина `load_replay`: текст реплея уже прочитан.
///
/// Отделена ради тестов: файлы реплеев в репозитории не хранятся,
/// и тест собирает текст сам. `name` это имя для сообщений.
fn load_replay_text(state: &mut ServerState, name: &str, text: &str) -> Result<String, String> {
    let replay = match parse_replay(text) {
        Ok(replay) => replay,
        Err(message) => return Err(format!("{name}: {message}")),
    };
    let map = files::load_scenario_map(&state.root, &replay.scenario)?;

    // Реплей другой версии симуляции загружается, но хеш не сверяется:
    // при других правилах он разойдётся заведомо. Пройти такой реплей
    // по шагам всё равно полезно. `tools replay` в этом случае
    // отказывается: его дело именно сверка.
    // `if` это выражение: каждая ветка даёт пару «что сверять, что
    // сообщить», и пара сразу разбирается на две переменные.
    let (replay_check, replay_line) = if replay.sim_version == sim::SIM_VERSION {
        let tick = Tick::from_raw(replay.scenario.ticks);
        let check = ReplayCheck {
            tick,
            hash: replay.hash,
        };
        let line = format!(
            "replay recorded by sim v{}, hash {} at tick {}",
            replay.sim_version,
            replay.hash,
            tick.raw()
        );
        (Some(check), line)
    } else {
        let line = format!(
            "warning: replay recorded by sim v{}, this build is sim v{}; \
             its hash will not be checked",
            replay.sim_version,
            sim::SIM_VERSION
        );
        (None, line)
    };

    state.world = Some(build_world(&replay.scenario, map));
    state.replay_check = replay_check;
    state.event_log.clear();

    Ok(format!(
        "loaded replay '{name}'\n{}\n{replay_line}",
        scenario_summary(&replay.scenario)
    ))
}

/// Инструмент `advance`: несколько шагов симуляции.
pub fn advance(state: &mut ServerState, arguments: &Value) -> Result<String, String> {
    // Аргумент проверяется раньше, чем наличие мира: порядок не важен,
    // но так обе проверки стоят до первого шага.
    let ticks = ticks_argument(arguments)?;
    let world = match &mut state.world {
        Some(world) => world,
        None => {
            return Err(NO_WORLD.to_string());
        }
    };

    // Строка о сверке с реплеем, если его тик пройден в этом вызове.
    let mut replay_line: Option<String> = None;
    for _ in 0..ticks {
        // Номер берётся до шага: после него `world.tick` уже следующий.
        let tick = world.tick;
        world.step();
        for event in &world.events {
            state.event_log.push(LoggedEvent {
                tick,
                event: *event,
            });
        }
        // Сверка стоит внутри цикла: тик реплея может оказаться
        // в середине большого шага, а хеш нужен именно на нём.
        if let Some(check) = &state.replay_check
            && world.tick == check.tick
        {
            let hash = world.hash();
            if hash == check.hash {
                replay_line = Some(format!(
                    "replay ok: tick {} has the recorded hash",
                    check.tick.raw()
                ));
            } else {
                replay_line = Some(format!(
                    "replay hash mismatch at tick {}: expected {}, got {hash}",
                    check.tick.raw(),
                    check.hash
                ));
            }
        }
    }

    // В отладочной сборке `step()` проверяет мир сам после каждого шага.
    // В выпускной он этого не делает, поэтому здесь одна проверка в конце
    // (как в `run_scenario`): хеш испорченного мира сообщать нельзя.
    check_invariants(world);

    let mut text = format!(
        "tick {}, units {}\nhash {}",
        world.tick.raw(),
        world.units.len(),
        world.hash()
    );
    if let Some(replay_line) = replay_line {
        text.push('\n');
        text.push_str(&replay_line);
    }
    Ok(text)
}

/// Строка о загруженном сценарии: версия симуляции, сид, карта, сколько
/// юнитов и приказов, сколько тиков сценарий просит пройти.
fn scenario_summary(scenario: &Scenario) -> String {
    format!(
        "sim v{}, seed {}, map {}, units {}, commands {}, scenario ticks {}",
        sim::SIM_VERSION,
        scenario.seed,
        scenario.map_path,
        scenario.units.len(),
        scenario.orders.len(),
        scenario.ticks
    )
}

/// Аргумент `path`: обязательная строка.
fn path_argument(arguments: &Value) -> Result<&str, String> {
    match arguments.get("path").and_then(Value::as_str) {
        Some(path) => Ok(path),
        None => Err("'path' must be a string".to_string()),
    }
}

/// Аргумент `ticks`: целое от 1 до `MAX_ADVANCE_TICKS`.
fn ticks_argument(arguments: &Value) -> Result<u64, String> {
    // `as_u64` даёт число, только если в JSON стоит целое без знака:
    // для отрицательного, дробного, строки и пропущенного поля это `None`.
    match arguments.get("ticks").and_then(Value::as_u64) {
        Some(ticks) if (1..=MAX_ADVANCE_TICKS).contains(&ticks) => Ok(ticks),
        Some(_) | None => Err(format!(
            "'ticks' must be a whole number from 1 to {MAX_ADVANCE_TICKS}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scenario::parse::parse_scenario;
    use scenario::replay::{record, write_replay};
    use serde_json::json;
    use sim::hash::WorldHash;
    use sim::map::Map;
    use std::path::Path;

    /// Хеш сценария `two_units.txt` после его десяти тиков, тот же, что
    /// печатает `tools run` (эталон из `sim`).
    const TWO_UNITS_HASH: &str = "9451fb1763ef0383";

    /// Сервер, который ищет файлы от корня репозитория.
    fn new_state() -> ServerState {
        let mut state = ServerState::new();
        state.root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        state
    }

    /// Сервер с загруженным `two_units.txt`.
    fn state_with_two_units() -> ServerState {
        let mut state = new_state();
        load_scenario(&mut state, &json!({ "path": "scenarios/two_units.txt" }))
            .expect("сценарий из репозитория загружается");
        state
    }

    /// Тик загруженного мира.
    fn world_tick(state: &ServerState) -> Tick {
        state.world.as_ref().expect("мир загружен").tick
    }

    /// Текст реплея сценария `two_units.txt`, записанный этой сборкой.
    fn two_units_replay_text() -> String {
        let text = include_str!("../../../scenarios/two_units.txt");
        let scenario = parse_scenario(text).expect("сценарий из репозитория правильный");
        // Та же карта, что в файле `maps/flat_64.txt`.
        write_replay(&record(scenario, &Map::new(64, 64)))
    }

    /// Сообщение неудачи; успех здесь это ошибка теста.
    fn failure(result: Result<String, String>) -> String {
        match result {
            Ok(text) => panic!("ожидалась неудача, а инструмент ответил: {text}"),
            Err(message) => message,
        }
    }

    #[test]
    fn load_scenario_builds_the_world_at_tick_zero() {
        let mut state = new_state();
        let text = load_scenario(&mut state, &json!({ "path": "scenarios/two_units.txt" }));
        assert_eq!(
            text,
            Ok(format!(
                "loaded scenario 'scenarios/two_units.txt'\n\
                 sim v{}, seed 2026, map maps/flat_64.txt, units 2, commands 2, scenario ticks 10",
                sim::SIM_VERSION
            ))
        );
        let world = state.world.as_ref().expect("мир загружен");
        assert_eq!(world.tick, Tick::ZERO);
        assert_eq!(world.units.len(), 2);
        assert_eq!(world.commands.len(), 2);
        assert_eq!(state.replay_check, None);
    }

    #[test]
    fn scenario_advanced_through_the_server_gives_the_hash_of_tools_run() {
        // Критерий вехи: одним вызовом на 10 тиков.
        let mut state = state_with_two_units();
        assert_eq!(
            advance(&mut state, &json!({ "ticks": 10 })),
            Ok(format!("tick 10, units 2\nhash {TWO_UNITS_HASH}"))
        );
    }

    #[test]
    fn two_advances_give_the_hash_of_one() {
        // Критерий вехи: двумя вызовами по 5 тиков.
        let mut state = state_with_two_units();
        let first = advance(&mut state, &json!({ "ticks": 5 })).expect("первый вызов");
        assert!(first.starts_with("tick 5, units 2\nhash "), "{first}");
        assert_ne!(first, format!("tick 5, units 2\nhash {TWO_UNITS_HASH}"));
        assert_eq!(world_tick(&state), Tick::from_raw(5));

        assert_eq!(
            advance(&mut state, &json!({ "ticks": 5 })),
            Ok(format!("tick 10, units 2\nhash {TWO_UNITS_HASH}"))
        );
        assert_eq!(world_tick(&state), Tick::from_raw(10));
    }

    #[test]
    fn advance_reports_the_hash_of_the_world_it_left() {
        let mut state = state_with_two_units();
        let text = advance(&mut state, &json!({ "ticks": 3 })).expect("шаги сделаны");
        let world = state.world.as_ref().expect("мир загружен");
        assert_eq!(text, format!("tick 3, units 2\nhash {}", world.hash()));
    }

    #[test]
    fn advance_without_a_world_fails() {
        let mut state = new_state();
        let message = failure(advance(&mut state, &json!({ "ticks": 5 })));
        assert_eq!(
            message,
            "no world loaded: call load_scenario or load_replay first"
        );
        assert!(state.world.is_none());
    }

    #[test]
    fn advance_rejects_bad_tick_counts_and_leaves_the_world_alone() {
        let mut state = state_with_two_units();
        advance(&mut state, &json!({ "ticks": 3 })).expect("шаги сделаны");
        let hash_before = state.world.as_ref().expect("мир загружен").hash();

        let expected = "'ticks' must be a whole number from 1 to 100000";
        let bad_arguments = [
            json!({ "ticks": 0 }),
            json!({ "ticks": -5 }),
            json!({ "ticks": 2.5 }),
            json!({ "ticks": "10" }),
            json!({ "ticks": 100_001 }),
            json!({ "ticks": null }),
            json!({}),
        ];
        for arguments in &bad_arguments {
            let message = failure(advance(&mut state, arguments));
            assert_eq!(message, expected, "аргументы: {arguments}");
        }

        assert_eq!(world_tick(&state), Tick::from_raw(3));
        assert_eq!(
            state.world.as_ref().expect("мир загружен").hash(),
            hash_before
        );
    }

    #[test]
    fn advance_accepts_the_largest_allowed_count() {
        // Предел включён в разрешённые значения. Сценарий короткий:
        // юниты быстро встают, и сто тысяч шагов идут недолго.
        let mut state = state_with_two_units();
        let text = advance(&mut state, &json!({ "ticks": MAX_ADVANCE_TICKS })).expect("шаги");
        assert!(text.starts_with("tick 100000, units 2\n"), "{text}");
    }

    #[test]
    fn load_scenario_rejects_a_missing_or_wrong_path_argument() {
        let mut state = new_state();
        for arguments in [json!({}), json!({ "path": 5 }), json!({ "path": null })] {
            let message = failure(load_scenario(&mut state, &arguments));
            assert_eq!(message, "'path' must be a string", "аргументы: {arguments}");
        }
        assert!(state.world.is_none());
    }

    #[test]
    fn load_scenario_names_the_file_it_could_not_use() {
        let mut state = new_state();

        // Файла нет.
        let message = failure(load_scenario(
            &mut state,
            &json!({ "path": "scenarios/no_such.txt" }),
        ));
        assert!(message.starts_with("cannot read '"), "{message}");
        assert!(message.contains("scenarios/no_such.txt"), "{message}");

        // Файл есть, но это карта, а не сценарий.
        let message = failure(load_scenario(
            &mut state,
            &json!({ "path": "maps/example.txt" }),
        ));
        assert!(message.contains("maps/example.txt: line "), "{message}");

        assert!(state.world.is_none());
    }

    #[test]
    fn failed_load_keeps_the_previous_world() {
        let mut state = state_with_two_units();
        advance(&mut state, &json!({ "ticks": 4 })).expect("шаги сделаны");

        failure(load_scenario(
            &mut state,
            &json!({ "path": "scenarios/no_such.txt" }),
        ));
        failure(load_replay(
            &mut state,
            &json!({ "path": "no_such.replay" }),
        ));
        failure(load_replay_text(&mut state, "bad.replay", "seed 1\n"));

        assert_eq!(world_tick(&state), Tick::from_raw(4));
    }

    #[test]
    fn loading_again_replaces_the_world() {
        let mut state = new_state();
        load_replay_text(&mut state, "two_units.replay", &two_units_replay_text())
            .expect("реплей загружается");
        advance(&mut state, &json!({ "ticks": 4 })).expect("шаги сделаны");
        assert!(state.replay_check.is_some());

        load_scenario(&mut state, &json!({ "path": "scenarios/crossing.txt" }))
            .expect("сценарий из репозитория загружается");
        assert_eq!(world_tick(&state), Tick::ZERO);
        // Сценарий ничего не обещает: ожидание реплея сброшено.
        assert_eq!(state.replay_check, None);
    }

    #[test]
    fn load_replay_reports_what_the_replay_promises() {
        let mut state = new_state();
        let text = load_replay_text(&mut state, "two_units.replay", &two_units_replay_text());
        assert_eq!(
            text,
            Ok(format!(
                "loaded replay 'two_units.replay'\n\
                 sim v{version}, seed 2026, map maps/flat_64.txt, units 2, commands 2, \
                 scenario ticks 10\n\
                 replay recorded by sim v{version}, hash {TWO_UNITS_HASH} at tick 10",
                version = sim::SIM_VERSION
            ))
        );
        assert_eq!(world_tick(&state), Tick::ZERO);
        assert_eq!(
            state.replay_check,
            Some(ReplayCheck {
                tick: Tick::from_raw(10),
                hash: WorldHash::from_raw(0x9451_fb17_63ef_0383),
            })
        );
    }

    #[test]
    fn load_replay_reads_the_file_named_by_path() {
        let mut state = new_state();
        let message = failure(load_replay(
            &mut state,
            &json!({ "path": "no_such.replay" }),
        ));
        assert!(message.starts_with("cannot read '"), "{message}");
        assert!(message.contains("no_such.replay"), "{message}");

        // Сценарий это не реплей: в нём нет строк `version` и `hash`.
        let message = failure(load_replay(
            &mut state,
            &json!({ "path": "scenarios/two_units.txt" }),
        ));
        assert_eq!(
            message,
            "scenarios/two_units.txt: replay has no 'version' line"
        );

        let message = failure(load_replay(&mut state, &json!({})));
        assert_eq!(message, "'path' must be a string");
    }

    #[test]
    fn advance_to_the_tick_of_the_replay_confirms_the_hash() {
        let mut state = new_state();
        load_replay_text(&mut state, "two_units.replay", &two_units_replay_text())
            .expect("реплей загружается");

        // До тика реплея сверять нечего.
        let before = advance(&mut state, &json!({ "ticks": 4 })).expect("шаги сделаны");
        assert!(!before.contains("replay"), "{before}");

        assert_eq!(
            advance(&mut state, &json!({ "ticks": 6 })),
            Ok(format!(
                "tick 10, units 2\nhash {TWO_UNITS_HASH}\n\
                 replay ok: tick 10 has the recorded hash"
            ))
        );

        // После тика реплея сверка не повторяется.
        let after = advance(&mut state, &json!({ "ticks": 1 })).expect("шаги сделаны");
        assert!(!after.contains("replay"), "{after}");
    }

    #[test]
    fn advance_past_the_tick_of_the_replay_still_checks_it() {
        // Тик 10 пройден внутри шага на 25: хеш сверяется на тике 10,
        // а в ответе стоит хеш тика 25.
        let mut state = new_state();
        load_replay_text(&mut state, "two_units.replay", &two_units_replay_text())
            .expect("реплей загружается");
        let text = advance(&mut state, &json!({ "ticks": 25 })).expect("шаги сделаны");
        assert!(text.starts_with("tick 25, units 2\nhash "), "{text}");
        assert!(
            text.ends_with("\nreplay ok: tick 10 has the recorded hash"),
            "{text}"
        );
    }

    #[test]
    fn replay_with_another_hash_is_reported_as_a_mismatch() {
        let replay_text = two_units_replay_text().replace(TWO_UNITS_HASH, "0123456789abcdef");
        let mut state = new_state();
        load_replay_text(&mut state, "edited.replay", &replay_text).expect("реплей загружается");
        // Расхождение это находка, а не неудача инструмента: ответ `Ok`.
        assert_eq!(
            advance(&mut state, &json!({ "ticks": 10 })),
            Ok(format!(
                "tick 10, units 2\nhash {TWO_UNITS_HASH}\n\
                 replay hash mismatch at tick 10: expected 0123456789abcdef, got {TWO_UNITS_HASH}"
            ))
        );
    }

    #[test]
    fn replay_of_another_sim_version_loads_with_a_warning_and_is_not_checked() {
        let other_version = sim::SIM_VERSION + 1;
        let replay_text = two_units_replay_text().replace(
            &format!("version {}", sim::SIM_VERSION),
            &format!("version {other_version}"),
        );
        let mut state = new_state();
        let text = load_replay_text(&mut state, "old.replay", &replay_text)
            .expect("реплей другой версии всё равно загружается");
        assert!(
            text.ends_with(&format!(
                "\nwarning: replay recorded by sim v{other_version}, this build is sim v{}; \
                 its hash will not be checked",
                sim::SIM_VERSION
            )),
            "{text}"
        );
        assert_eq!(state.replay_check, None);
        assert_eq!(world_tick(&state), Tick::ZERO);

        let advanced = advance(&mut state, &json!({ "ticks": 10 })).expect("шаги сделаны");
        assert!(!advanced.contains("replay"), "{advanced}");
    }
}
