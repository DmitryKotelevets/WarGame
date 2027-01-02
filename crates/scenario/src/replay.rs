//! Реплей: сценарий вместе с версией симуляции и итоговым хешем.
//!
//! Реплей отвечает на вопрос «даёт ли эта сборка тот же мир, что и та,
//! на которой прогон записан». Для этого в файле лежит всё, от чего
//! зависит прогон (сид, имя карты, юниты, приказы с тиками), и то, с чем его
//! сверить (версия правил и хеш мира после последнего тика).
//!
//! Формат тот же, что у сценария (`parse.rs`), плюс две строки:
//!
//! ```text
//! version 41                # sim::SIM_VERSION на момент записи
//! hash bf123d5b4ef88c36     # хеш мира после последнего тика
//! seed 2026
//! ticks 10
//! map maps/flat_64.txt
//! armor                     # только если броня в сценарии есть
//! squads                    # только если в сценарии есть отряды
//! unit 3 4 infantry first
//! at 2 move 0 10 -20
//! at 5 group 40 30 0 2 3 4
//! at 6 attack 4 0 2
//! at 6 attack_move 40 30 0 2
//! at 6 stance hold_position 0 2
//! at 6 face 0 1 0 2
//! at 7 spawn 20 30 vehicle second
//! ```
//!
//! Вид и сторона юнита пишутся всегда, хотя сценарий разрешает
//! их опускать. Групповой приказ пишется одной строкой, номера юнитов
//! по одному: диапазоны `A-B` сценария это удобство для человека, а реплей пишет
//! ровно то, что было приказано.
//!
//! От карты в реплее только имя файла, а не содержимое: если файл
//! карты после записи изменили, проверка сообщит, что хеш разошёлся,
//! и причину не назовёт.
//!
//! Отдельного формата нет намеренно: сценарий и реплей описывают одно
//! и то же, и второй разбор тех же строк был бы повторением. Строки
//! `unit` остаются в реплее: это юниты, стоящие до первого тика. Юниты,
//! созданные по ходу прогона, записаны строками `at <tick> spawn`,
//! тоже всегда с видом и стороной.
//!
//! Записывать пока можно только прогон сценария: приказы игрока из клиента
//! в реплей ещё не попадают. Крейт `scenario` клиенту виден, так что
//! переносить этот модуль для этого уже не придётся.

use crate::parse::{Scenario, ScenarioAction, parse_scenario};
use crate::run::{RunSummary, run_scenario};
use sim::fixed::Fixed;
use sim::hash::WorldHash;
use sim::map::Map;

/// Записанный прогон.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Replay {
    /// `sim::SIM_VERSION` сборки, которая записала реплей.
    pub sim_version: u32,
    /// Хеш мира после последнего тика.
    pub hash: WorldHash,
    /// С чего мир начинался и какие приказы получал.
    pub scenario: Scenario,
}

/// Прогоняет сценарий на карте `map` и возвращает его реплей.
///
/// Сценарий передаётся во владение (без `&`): он целиком переезжает
/// в реплей, и копировать его незачем.
pub fn record(scenario: Scenario, map: &Map) -> Replay {
    let summary = run_scenario(&scenario, map);
    Replay {
        sim_version: sim::SIM_VERSION,
        hash: summary.hash,
        scenario,
    }
}

/// Текст файла реплея. `parse_replay` от этого текста возвращает
/// реплей, равный исходному.
pub fn write_replay(replay: &Replay) -> String {
    let mut text = String::new();
    text.push_str(&format!("version {}\n", replay.sim_version));
    text.push_str(&format!("hash {}\n", replay.hash));
    text.push_str(&format!("seed {}\n", replay.scenario.seed));
    text.push_str(&format!("ticks {}\n", replay.scenario.ticks));
    text.push_str(&format!("map {}\n", replay.scenario.map_path));
    if replay.scenario.has_armor {
        text.push_str("armor\n");
    }
    if replay.scenario.has_squads {
        text.push_str("squads\n");
    }

    for unit in &replay.scenario.units {
        let x = whole_coordinate(unit.position.x);
        let y = whole_coordinate(unit.position.y);
        // Вид и сторона пишутся всегда: реплей не полагается на правило
        // сценария «без слова это пехота первой стороны».
        let kind = sim::world_dump::kind_text(unit.kind);
        let side = sim::world_dump::side_text(unit.side);
        text.push_str(&format!("unit {x} {y} {kind} {side}\n"));
    }

    // Приказы идут в том же порядке, что в сценарии: приказы одного тика
    // применяются в порядке постановки, и перестановка изменила бы мир.
    for order in &replay.scenario.orders {
        let tick = order.tick.raw();
        match &order.action {
            ScenarioAction::Move { unit, target } => {
                let x = whole_coordinate(target.x);
                let y = whole_coordinate(target.y);
                text.push_str(&format!("at {tick} move {unit} {x} {y}\n"));
            }
            ScenarioAction::MoveGroup { units, target } => {
                let x = whole_coordinate(target.x);
                let y = whole_coordinate(target.y);
                let numbers = unit_numbers(units);
                text.push_str(&format!("at {tick} group {x} {y} {numbers}\n"));
            }
            ScenarioAction::Attack { units, target } => {
                let numbers = unit_numbers(units);
                text.push_str(&format!("at {tick} attack {target} {numbers}\n"));
            }
            ScenarioAction::AttackMove { units, target } => {
                let x = whole_coordinate(target.x);
                let y = whole_coordinate(target.y);
                let numbers = unit_numbers(units);
                text.push_str(&format!("at {tick} attack_move {x} {y} {numbers}\n"));
            }
            ScenarioAction::SetStance { units, stance } => {
                let stance = sim::world_dump::stance_text(*stance);
                let numbers = unit_numbers(units);
                text.push_str(&format!("at {tick} stance {stance} {numbers}\n"));
            }
            ScenarioAction::Face { units, direction } => {
                let x = whole_coordinate(direction.x);
                let y = whole_coordinate(direction.y);
                let numbers = unit_numbers(units);
                text.push_str(&format!("at {tick} face {x} {y} {numbers}\n"));
            }
            ScenarioAction::Spawn {
                position,
                kind,
                side,
            } => {
                let x = whole_coordinate(position.x);
                let y = whole_coordinate(position.y);
                // Вид и сторона пишутся всегда, как в строке `unit`.
                let kind = sim::world_dump::kind_text(*kind);
                let side = sim::world_dump::side_text(*side);
                text.push_str(&format!("at {tick} spawn {x} {y} {kind} {side}\n"));
            }
        }
    }

    text
}

/// Номера юнитов через пробел, по одному, без диапазонов: реплей пишет
/// ровно то, что было приказано, в том же порядке.
fn unit_numbers(units: &[usize]) -> String {
    let mut numbers = Vec::new();
    for unit in units {
        numbers.push(unit.to_string());
    }
    numbers.join(" ")
}

/// Координата целым числом, как её хранит файл.
///
/// Дробная или слишком большая координата это паника: записать её
/// округлённой значит получить реплей другого мира. Из файла сценария
/// такие не приходят, туда попадают только целые `i32`.
fn whole_coordinate(value: Fixed) -> i32 {
    let whole = match i32::try_from(value.floor_to_int()) {
        Ok(whole) => whole,
        Err(_) => panic!("write_replay: coordinate does not fit in i32"),
    };
    if Fixed::from_int(whole) != value {
        panic!("write_replay: coordinate is not a whole number");
    }
    whole
}

/// Разбирает текст реплея. Ошибка это готовое сообщение для человека
/// на английском, с номером строки, если ошибка в конкретной строке.
pub fn parse_replay(text: &str) -> Result<Replay, String> {
    // `None`, пока строка не встретилась: так видно и отсутствие
    // строки, и её повтор (как в `parse_scenario`).
    let mut sim_version: Option<u32> = None;
    let mut hash: Option<WorldHash> = None;
    // Тот же текст без строк `version` и `hash`: его разберёт
    // `parse_scenario`. На месте убранной строки остаётся пустая, поэтому
    // номера строк в его ошибках совпадают с номерами в файле.
    let mut scenario_text = String::new();

    for (index, line) in text.lines().enumerate() {
        let line_number = index + 1;

        let content = match line.find('#') {
            Some(comment_start) => &line[..comment_start],
            None => line,
        };
        let words: Vec<&str> = content.split_whitespace().collect();
        let first_word = if words.is_empty() { "" } else { words[0] };

        match first_word {
            "version" => {
                if words.len() != 2 {
                    return Err(format!("line {line_number}: expected 'version <number>'"));
                }
                if sim_version.is_some() {
                    return Err(format!("line {line_number}: 'version' is given twice"));
                }
                sim_version = Some(parse_version(words[1], line_number)?);
            }
            "hash" => {
                if words.len() != 2 {
                    return Err(format!(
                        "line {line_number}: expected 'hash <16 hex digits>'"
                    ));
                }
                if hash.is_some() {
                    return Err(format!("line {line_number}: 'hash' is given twice"));
                }
                hash = Some(parse_hash(words[1], line_number)?);
            }
            // Всё остальное, включая пустые строки и ошибки, уходит
            // разбору сценария как есть.
            _ => scenario_text.push_str(line),
        }
        scenario_text.push('\n');
    }

    let sim_version = match sim_version {
        Some(sim_version) => sim_version,
        None => return Err("replay has no 'version' line".to_string()),
    };
    let hash = match hash {
        Some(hash) => hash,
        None => return Err("replay has no 'hash' line".to_string()),
    };
    let scenario = parse_scenario(&scenario_text)?;

    Ok(Replay {
        sim_version,
        hash,
        scenario,
    })
}

/// Версия симуляции из одного слова.
fn parse_version(word: &str, line_number: usize) -> Result<u32, String> {
    match word.parse::<u32>() {
        Ok(version) => Ok(version),
        Err(_) => Err(format!(
            "line {line_number}: '{word}' is not a version number"
        )),
    }
}

/// Хеш из одного слова: ровно 16 шестнадцатеричных цифр, как его
/// печатает `WorldHash`.
fn parse_hash(word: &str, line_number: usize) -> Result<WorldHash, String> {
    let error = format!("line {line_number}: '{word}' is not a hash of 16 hex digits");

    // Проверка по символам нужна до `from_str_radix`: он принял бы
    // и короткое число, и знак `+` в начале.
    if word.len() != 16 {
        return Err(error);
    }
    for character in word.chars() {
        if !character.is_ascii_hexdigit() {
            return Err(error);
        }
    }
    match u64::from_str_radix(word, 16) {
        Ok(raw) => Ok(WorldHash::from_raw(raw)),
        Err(_) => Err(error),
    }
}

/// Прогоняет реплей заново на карте `map` и сверяет результат
/// с записанным. `Ok` значит: эта сборка дала тот же хеш.
pub fn check_replay(replay: &Replay, map: &Map) -> Result<RunSummary, String> {
    // Версия проверяется до прогона: при других правилах хеш разойдётся
    // заведомо, и сообщение «хеш не сошёлся» скрыло бы настоящую причину.
    if replay.sim_version != sim::SIM_VERSION {
        return Err(format!(
            "replay was recorded by sim v{}, this build is sim v{}",
            replay.sim_version,
            sim::SIM_VERSION
        ));
    }

    let summary = run_scenario(&replay.scenario, map);
    if summary.hash != replay.hash {
        return Err(format!(
            "replay diverged: recorded hash {}, this run gives {}",
            replay.hash, summary.hash
        ));
    }
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::ScenarioOrder;
    use sim::tick::Tick;
    use sim::vec2::Vec2Fixed;

    /// Хеш сценария `two_units`: эталон из `sim`
    /// (`reference_hash_with_commands`).
    const TWO_UNITS_HASH: u64 = 0xbf12_3d5b_4ef8_8c36;

    /// Ровная карта 64 на 64, как `maps/flat_64.txt`, которую называют
    /// оба сценария репозитория.
    fn flat_map() -> Map {
        Map::new(64, 64)
    }

    /// Сценарий из файла репозитория. Текст вставлен при сборке.
    fn two_units() -> Scenario {
        parse_scenario(include_str!("../../../scenarios/two_units.txt"))
            .expect("сценарий правильный")
    }

    fn crossing() -> Scenario {
        parse_scenario(include_str!("../../../scenarios/crossing.txt"))
            .expect("сценарий правильный")
    }

    /// Ошибка разбора текста. Если разбор удался, тест падает.
    fn error_of(text: &str) -> String {
        match parse_replay(text) {
            Ok(replay) => panic!("реплей должен быть отвергнут, а получен {replay:?}"),
            Err(message) => message,
        }
    }

    #[test]
    fn record_keeps_version_hash_and_scenario() {
        let replay = record(two_units(), &flat_map());
        assert_eq!(replay.sim_version, sim::SIM_VERSION);
        assert_eq!(replay.hash, WorldHash::from_raw(TWO_UNITS_HASH));
        assert_eq!(replay.scenario, two_units());
    }

    #[test]
    fn written_replay_has_the_documented_lines() {
        let text = write_replay(&record(two_units(), &flat_map()));
        assert_eq!(
            text,
            "version 41\n\
             hash bf123d5b4ef88c36\n\
             seed 2026\n\
             ticks 10\n\
             map maps/flat_64.txt\n\
             unit 3 4 infantry first\n\
             unit -5 6 infantry first\n\
             at 2 move 0 10 -20\n\
             at 100 move 1 -30 40\n"
        );
    }

    /// Техника и пехотинец; техника едет вбок от своего курса.
    fn mixed_kinds() -> Scenario {
        parse_scenario(
            "seed 7\nticks 60\nmap maps/flat_64.txt\nunit 10 10 vehicle\nunit 20 10\nat 0 move 0 10 30\n",
        )
        .expect("сценарий правильный")
    }

    #[test]
    fn written_replay_names_the_kind_of_every_unit() {
        let text = write_replay(&record(mixed_kinds(), &flat_map()));
        assert!(
            text.contains("\nunit 10 10 vehicle first\nunit 20 10 infantry first\n"),
            "{text}"
        );
    }

    #[test]
    fn replay_with_a_vehicle_is_read_back_and_passes_the_check() {
        let replay = record(mixed_kinds(), &flat_map());
        let parsed = parse_replay(&write_replay(&replay)).expect("реплей правильный");
        assert_eq!(parsed, replay);
        assert_eq!(parsed.scenario.units[0].kind, sim::unit::UnitKind::Vehicle);
        let summary = check_replay(&parsed, &flat_map()).expect("хеш сходится");
        assert_eq!(summary.hash, replay.hash);
    }

    #[test]
    fn armor_survives_write_and_parse_and_passes_the_check() {
        // Без строки `armor` в реплее её нет: см. тест
        // `written_replay_has_the_documented_lines`.
        let mut scenario = mixed_kinds();
        scenario.has_armor = true;
        let replay = record(scenario, &flat_map());
        let text = write_replay(&replay);
        assert!(
            text.contains("\nmap maps/flat_64.txt\narmor\nunit "),
            "{text}"
        );
        let parsed = parse_replay(&text).expect("реплей правильный");
        assert_eq!(parsed, replay);
        check_replay(&parsed, &flat_map()).expect("хеш сходится");
        // Броня в хеше: без неё тот же сценарий даёт другой мир.
        assert_ne!(replay.hash, record(mixed_kinds(), &flat_map()).hash);
    }

    #[test]
    fn squads_survive_write_and_parse_and_pass_the_check() {
        let mut scenario = mixed_kinds();
        scenario.has_armor = true;
        scenario.has_squads = true;
        let replay = record(scenario, &flat_map());
        let text = write_replay(&replay);
        assert!(text.contains("\narmor\nsquads\nunit "), "{text}");
        let parsed = parse_replay(&text).expect("реплей правильный");
        assert_eq!(parsed, replay);
        check_replay(&parsed, &flat_map()).expect("хеш сходится");
    }

    #[test]
    fn replay_keeps_the_side_of_every_unit() {
        let scenario = parse_scenario(
            "seed 7\nticks 9\nmap maps/flat_64.txt\nunit 10 10 vehicle second\n\
             at 2 spawn 20 10 infantry second\n",
        )
        .expect("сценарий правильный");
        let replay = record(scenario, &flat_map());
        let text = write_replay(&replay);
        assert!(text.contains("\nunit 10 10 vehicle second\n"), "{text}");
        assert!(
            text.contains("\nat 2 spawn 20 10 infantry second\n"),
            "{text}"
        );
        assert_eq!(parse_replay(&text), Ok(replay));
    }

    #[test]
    fn replay_without_kind_words_is_read_as_infantry() {
        // Так писались реплеи до шага 6.5.1.
        let replay = record(two_units(), &flat_map());
        let old_text = format!(
            "version {}\nhash {}\nseed 2026\nticks 10\nmap maps/flat_64.txt\n\
             unit 3 4\nunit -5 6\nat 2 move 0 10 -20\nat 100 move 1 -30 40\n",
            replay.sim_version, replay.hash
        );
        assert_eq!(parse_replay(&old_text), Ok(replay));
    }

    #[test]
    fn write_then_parse_gives_the_same_replay() {
        // `crossing` несёт отрицательные и большие координаты и два
        // приказа одному юниту на один тик.
        for scenario in [two_units(), crossing()] {
            let replay = record(scenario, &flat_map());
            let parsed = parse_replay(&write_replay(&replay)).expect("реплей правильный");
            assert_eq!(parsed, replay);
        }
    }

    #[test]
    fn version_and_hash_lines_may_stand_anywhere_and_carry_comments() {
        let parsed = parse_replay(
            "seed 7\n  hash   00000000000000ff # итог\nticks 0\nmap a.txt\n\nversion 3#версия\n",
        )
        .expect("реплей правильный");
        assert_eq!(parsed.sim_version, 3);
        assert_eq!(parsed.hash, WorldHash::from_raw(0xff));
        assert_eq!(parsed.scenario.seed, 7);
        assert_eq!(parsed.scenario.ticks, 0);
        assert_eq!(parsed.scenario.map_path, "a.txt");
    }

    #[test]
    fn recorded_replay_passes_the_check() {
        for scenario in [two_units(), crossing()] {
            let expected = run_scenario(&scenario, &flat_map());
            let replay = record(scenario, &flat_map());
            assert_eq!(check_replay(&replay, &flat_map()), Ok(expected));
        }
    }

    #[test]
    fn wrong_hash_fails_the_check_and_names_both_hashes() {
        let mut replay = record(two_units(), &flat_map());
        replay.hash = WorldHash::from_raw(0x1111_2222_3333_4444);
        let message = check_replay(&replay, &flat_map()).expect_err("хеш испорчен");
        assert!(message.contains("1111222233334444"), "{message}");
        assert!(message.contains("bf123d5b4ef88c36"), "{message}");
    }

    #[test]
    fn another_map_fails_the_check() {
        // Реплей записан на ровной карте, а проверяется на карте
        // с препятствием: карта входит в хеш, прогон обязан разойтись.
        let replay = record(two_units(), &flat_map());
        let mut walled = flat_map();
        walled.set_passable(sim::map::CellCoord { x: 0, y: 0 }, false);
        let message = check_replay(&replay, &walled).expect_err("карта другая");
        assert!(message.starts_with("replay diverged: "), "{message}");
    }

    #[test]
    fn other_version_fails_the_check_without_running() {
        // Приказ юниту, которого нет: прогон такого сценария это паника
        // в `run_scenario`. Раз паники нет, до прогона дело не дошло.
        let replay = Replay {
            sim_version: sim::SIM_VERSION + 1,
            hash: WorldHash::from_raw(0),
            scenario: Scenario {
                seed: 1,
                ticks: 1,
                map_path: "maps/flat_64.txt".to_string(),
                has_armor: false,
                has_squads: false,
                units: Vec::new(),
                orders: vec![ScenarioOrder {
                    tick: Tick::from_raw(0),
                    action: ScenarioAction::Move {
                        unit: 5,
                        target: Vec2Fixed::from_ints(1, 1),
                    },
                }],
            },
        };
        let message = check_replay(&replay, &flat_map()).expect_err("версия чужая");
        assert_eq!(
            message,
            format!(
                "replay was recorded by sim v{}, this build is sim v{}",
                sim::SIM_VERSION + 1,
                sim::SIM_VERSION
            )
        );
    }

    #[test]
    fn version_line_errors_name_the_line() {
        let tail = "hash 0000000000000000\nseed 1\nticks 1\n";
        assert_eq!(
            error_of(&format!("version 1\nversion 1\n{tail}")),
            "line 2: 'version' is given twice"
        );
        assert_eq!(
            error_of(&format!("version one\n{tail}")),
            "line 1: 'one' is not a version number"
        );
        assert_eq!(
            error_of(&format!("version -1\n{tail}")),
            "line 1: '-1' is not a version number"
        );
        assert_eq!(
            error_of(&format!("version 1 2\n{tail}")),
            "line 1: expected 'version <number>'"
        );
        assert_eq!(
            error_of(&format!("version\n{tail}")),
            "line 1: expected 'version <number>'"
        );
    }

    #[test]
    fn hash_line_errors_name_the_line() {
        let head = "version 1\nseed 1\nticks 1\n";
        assert_eq!(
            error_of(&format!(
                "{head}hash 0000000000000000\nhash 0000000000000000\n"
            )),
            "line 5: 'hash' is given twice"
        );
        // Короче 16 цифр, длиннее, не шестнадцатеричная цифра, знак.
        for word in [
            "2bf63f77",
            "7a93a5f34a4da3ab0",
            "2bf63f77e1c6a86g",
            "+bf63f77e1c6a86d",
        ] {
            assert_eq!(
                error_of(&format!("{head}hash {word}\n")),
                format!("line 4: '{word}' is not a hash of 16 hex digits")
            );
        }
        assert_eq!(
            error_of(&format!("{head}hash 0000000000000000 1\n")),
            "line 4: expected 'hash <16 hex digits>'"
        );
    }

    #[test]
    fn missing_version_or_hash_is_an_error() {
        assert_eq!(
            error_of("hash 0000000000000000\nseed 1\nticks 1\n"),
            "replay has no 'version' line"
        );
        assert_eq!(
            error_of("version 1\nseed 1\nticks 1\n"),
            "replay has no 'hash' line"
        );
    }

    #[test]
    fn scenario_errors_keep_their_line_numbers() {
        // Строки `version` и `hash` стоят выше ошибки: номер строки
        // в сообщении должен остаться номером строки файла.
        assert_eq!(
            error_of("version 1\nhash 0000000000000000\nseed 1\nticks 1\nspawn 1 2\n"),
            "line 5: unknown record 'spawn'"
        );
        assert_eq!(
            error_of("version 1\nhash 0000000000000000\nticks 1\n"),
            "scenario has no 'seed' line"
        );
    }

    #[test]
    fn scenario_parser_rejects_a_replay() {
        // `tools run` не должен молча принять реплей и пропустить сверку.
        let text = write_replay(&record(two_units(), &flat_map()));
        assert_eq!(
            parse_scenario(&text),
            Err("line 1: unknown record 'version'".to_string())
        );
    }

    #[test]
    #[should_panic(expected = "coordinate is not a whole number")]
    fn writing_a_fractional_coordinate_panics() {
        // Формат хранит только целые координаты. Дробную нельзя тихо
        // округлить: реплей описывал бы другой мир.
        let mut replay = record(two_units(), &flat_map());
        replay.scenario.units[0].position.x = Fixed::from_ratio(1, 2);
        write_replay(&replay);
    }

    /// Сценарий с групповым приказом: три юнита, диапазон в строке.
    fn with_attacks() -> Scenario {
        parse_scenario(
            "seed 1\nticks 90\nmap maps/flat_64.txt\n\
             unit 3 4\nunit 5 4\nunit 40 4 vehicle second\n\
             at 1 attack 2 0-1\n\
             at 50 attack_move 60 30 1 0\n",
        )
        .expect("сценарий правильный")
    }

    #[test]
    fn attack_orders_survive_write_and_parse_and_pass_the_check() {
        let replay = record(with_attacks(), &flat_map());
        let text = write_replay(&replay);
        assert!(
            text.ends_with("at 1 attack 2 0 1\nat 50 attack_move 60 30 1 0\n"),
            "{text}"
        );
        let parsed = parse_replay(&text).expect("реплей правильный");
        assert_eq!(parsed, replay);
        assert_eq!(
            run_scenario(&parsed.scenario, &flat_map()).hash,
            replay.hash
        );
    }

    #[test]
    fn facing_survives_write_and_parse_and_passes_the_check() {
        let text = "seed 1\nticks 200\nmap maps/flat_64.txt\n\
             unit 10 10 vehicle\nunit 20 10\n\
             at 1 group 40 10 0 1\nat 1 face -3 4 0 1\n";
        let scenario = parse_scenario(text).expect("сценарий правильный");
        let replay = record(scenario, &flat_map());
        let text = write_replay(&replay);
        assert!(text.ends_with("at 1 face -3 4 0 1\n"), "{text}");
        let parsed = parse_replay(&text).expect("реплей правильный");
        assert_eq!(parsed, replay);
        assert_eq!(
            run_scenario(&parsed.scenario, &flat_map()).hash,
            replay.hash
        );
    }

    #[test]
    fn stances_survive_write_and_parse_and_pass_the_check() {
        // Врагу приказано не стрелять: он гибнет без ответа, и хеш
        // отличается от прогона без этой строки.
        let text = "seed 1\nticks 300\nmap maps/flat_64.txt\n\
             unit 3 4\nunit 5 4\nunit 20 4 infantry second\n";
        let stances = "at 0 stance hold_fire 2\n\
             at 1 stance hold_position 0 1\nat 9 stance defensive 1\n\
             at 12 stance aggressive 0\n";
        let quiet = parse_scenario(&format!("{text}{stances}")).expect("сценарий правильный");
        let usual = parse_scenario(text).expect("сценарий правильный");

        let replay = record(quiet, &flat_map());
        let text = write_replay(&replay);
        assert!(text.ends_with(stances), "{text}");
        let parsed = parse_replay(&text).expect("реплей правильный");
        assert_eq!(parsed, replay);
        let hash = run_scenario(&parsed.scenario, &flat_map()).hash;
        assert_eq!(hash, replay.hash);
        assert_ne!(hash, run_scenario(&usual, &flat_map()).hash);
    }

    fn with_group() -> Scenario {
        parse_scenario(
            "seed 7\nticks 120\nmap maps/flat_64.txt\n\
             unit 10 10\nunit 13 10\nunit 16 10\n\
             at 1 move 0 5 5\n\
             at 1 group 40 -30 2 0-1\n",
        )
        .expect("сценарий правильный")
    }

    #[test]
    fn group_order_is_written_as_one_line_without_ranges() {
        let text = write_replay(&record(with_group(), &flat_map()));
        assert!(
            text.ends_with(
                "unit 16 10 infantry first\n\
                 at 1 move 0 5 5\n\
                 at 1 group 40 -30 2 0 1\n"
            ),
            "{text}"
        );
    }

    #[test]
    fn replay_with_a_group_order_survives_write_and_parse_and_passes_the_check() {
        let replay = record(with_group(), &flat_map());
        let parsed = parse_replay(&write_replay(&replay)).expect("реплей правильный");
        assert_eq!(parsed, replay);

        let summary = check_replay(&parsed, &flat_map()).expect("реплей сходится");
        assert_eq!(summary.hash, replay.hash);
    }

    /// Сценарий со строками `spawn`: один юнит с начала, двое появляются.
    fn with_spawns() -> Scenario {
        parse_scenario(
            "seed 9\nticks 60\nmap maps/flat_64.txt\nunit 10 10 vehicle\n\
             at 0 move 0 30 30\nat 4 spawn 20 20\nat 4 spawn 20 20 vehicle\n",
        )
        .expect("сценарий правильный")
    }

    #[test]
    fn spawn_order_is_written_with_its_kind() {
        let text = write_replay(&record(with_spawns(), &flat_map()));
        assert!(
            text.ends_with(
                "at 0 move 0 30 30\nat 4 spawn 20 20 infantry first\nat 4 spawn 20 20 vehicle first\n"
            ),
            "{text}"
        );
    }

    #[test]
    fn replay_with_spawn_orders_survives_write_and_parse_and_passes_the_check() {
        let replay = record(with_spawns(), &flat_map());
        let read_back = parse_replay(&write_replay(&replay)).expect("реплей правильный");
        assert_eq!(read_back, replay);
        let summary = check_replay(&read_back, &flat_map()).expect("реплей сходится");
        assert_eq!(summary.unit_count, 3);
    }
}
