//! Инструменты без окна: запуск сценариев и реплеев, MCP-сервер для агента.
//!
//! Команд пять:
//!
//! ```text
//! cargo run -p tools -- run scenarios/two_units.txt
//! cargo run -p tools -- record scenarios/two_units.txt two_units.replay
//! cargo run -p tools -- replay two_units.replay
//! cargo run -p tools -- map maps/example.txt
//! cargo run -p tools -- mcp
//! ```
//!
//! `run` читает сценарий (формат описан в `scenario.rs`), прогоняет
//! симуляцию (`run.rs`) и печатает две строки: сводку и хеш мира.
//! `record` делает то же и записывает реплей (`replay.rs`). `replay`
//! прогоняет реплей заново и сверяет хеш с записанным. `map` читает файл
//! карты (формат описан в `sim::map_text`) и печатает её символами.
//! `mcp` запускает MCP-сервер (`mcp.rs`): программа не завершается,
//! а отвечает на запросы из stdin, пока ввод не закроют.
//!
//! Сценарий и реплей называют свою карту строкой `map <файл>`. Этот путь,
//! как и пути в аргументах, считается от текущей папки: команды
//! запускаются из корня репозитория.
//!
//! Ошибка печатается в поток ошибок, программа завершается с кодом 1:
//! так скрипт или CI отличит неудачу от успеха, не читая текст.
//!
//! Этот файл только связывает программу с внешним миром: аргументы,
//! файлы, печать. Вся логика лежит в модулях рядом и покрыта тестами.

// Только тесты, поэтому модуль собирается лишь при `cargo test`.
#[cfg(test)]
mod determinism;
mod mcp;
mod replay;
mod run;
mod scenario;

// `Write` даёт файлу метод `write_all`, а stdout методы `flush` и запись
// через `writeln!`.
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    // Первый аргумент это имя самой программы, дальше то, что набрал
    // пользователь.
    let arguments: Vec<String> = std::env::args().collect();

    // Сервер не проходит через `execute`: та возвращает один текст
    // в конце работы, а серверу надо печатать ответы по ходу.
    if arguments.len() == 2 && arguments[1] == "mcp" {
        return mcp_command();
    }

    match execute(&arguments) {
        Ok(output) => {
            println!("{output}");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::from(1)
        }
    }
}

const USAGE: &str = "usage: tools run <scenario file>\n       \
                     tools record <scenario file> <replay file>\n       \
                     tools replay <replay file>\n       \
                     tools map <map file>\n       \
                     tools mcp";

/// Выполняет команду из аргументов. Возвращает текст для печати
/// или сообщение об ошибке.
fn execute(arguments: &[String]) -> Result<String, String> {
    if arguments.len() == 3 && arguments[1] == "run" {
        return run_command(&arguments[2]);
    }
    if arguments.len() == 4 && arguments[1] == "record" {
        return record_command(&arguments[2], &arguments[3]);
    }
    if arguments.len() == 3 && arguments[1] == "replay" {
        return replay_command(&arguments[2]);
    }
    if arguments.len() == 3 && arguments[1] == "map" {
        return map_command(&arguments[2]);
    }
    Err(USAGE.to_string())
}

/// `tools run`: прогон сценария.
fn run_command(scenario_path: &str) -> Result<String, String> {
    let scenario = load_scenario(scenario_path)?;
    let map = load_scenario_map(Path::new(""), &scenario)?;
    let summary = run::run_scenario(&scenario, &map);
    Ok(summary_text(scenario.seed, &summary))
}

/// `tools record`: прогон сценария и запись реплея в новый файл.
fn record_command(scenario_path: &str, replay_path: &str) -> Result<String, String> {
    let scenario = load_scenario(scenario_path)?;
    let map = load_scenario_map(Path::new(""), &scenario)?;
    // Сводка считается тем же прогоном, что и `tools run`. Реплей
    // прогоняет сценарий ещё раз сам: два прогона обязаны сойтись.
    let summary = run::run_scenario(&scenario, &map);
    let seed = scenario.seed;
    let replay = replay::record(scenario, &map);
    if replay.hash != summary.hash {
        return Err(format!(
            "two runs of '{scenario_path}' gave different hashes: {} and {}",
            summary.hash, replay.hash
        ));
    }
    let text = replay::write_replay(&replay);

    // `create_new` отказывается открывать существующий файл: реплей,
    // записанный раньше, случайно не затрётся.
    let mut file = match std::fs::File::create_new(replay_path) {
        Ok(file) => file,
        Err(error) => return Err(format!("cannot create '{replay_path}': {error}")),
    };
    match file.write_all(text.as_bytes()) {
        Ok(()) => {}
        Err(error) => return Err(format!("cannot write '{replay_path}': {error}")),
    }

    Ok(format!(
        "{}\nreplay written to '{replay_path}'",
        summary_text(seed, &summary)
    ))
}

/// `tools replay`: повторный прогон реплея и сверка хеша.
fn replay_command(replay_path: &str) -> Result<String, String> {
    let text = read_text(Path::new(replay_path))?;
    let replay = match replay::parse_replay(&text) {
        Ok(replay) => replay,
        Err(message) => return Err(format!("{replay_path}: {message}")),
    };
    let map = load_scenario_map(Path::new(""), &replay.scenario)?;
    let summary = match replay::check_replay(&replay, &map) {
        Ok(summary) => summary,
        Err(message) => return Err(format!("{replay_path}: {message}")),
    };
    Ok(format!(
        "{}\nreplay ok",
        summary_text(replay.scenario.seed, &summary)
    ))
}

/// `tools map`: рисунок карты символами.
fn map_command(map_path: &str) -> Result<String, String> {
    let map = load_map(Path::new(map_path))?;
    // Команда рисует саму карту, без сценария, поэтому юнитов на
    // рисунке нет: хранилище пустое.
    let units = sim::unit_store::UnitStore::new();
    let picture = sim::map_picture::map_picture(&map, &units);
    // Рисунок кончается переводом строки, а `main` добавит свой:
    // лишний убираем.
    Ok(format!(
        "map {} x {} cells\n{}",
        map.size_x(),
        map.size_y(),
        picture.trim_end()
    ))
}

/// `tools mcp`: MCP-сервер. Читает запросы из stdin по строке и отвечает
/// в stdout, пока ввод не закроют. Вся логика в `mcp::handle_line`.
///
/// В stdout здесь идёт только протокол: любая другая печать туда
/// сломала бы клиента. Сообщения для человека идут в поток ошибок.
fn mcp_command() -> ExitCode {
    // Состояние живёт всю работу сервера: в нём мир между вызовами.
    let mut state = mcp::ServerState::new();
    // `lock` забирает stdout на всё время работы, чтобы не захватывать
    // его заново на каждой строке.
    let mut output = std::io::stdout().lock();

    // `lines` отдаёт ввод по строке и ждёт, пока клиент пришлёт
    // следующую. Цикл кончается, когда клиент закрыл ввод: так он
    // просит сервер завершиться.
    for line in std::io::stdin().lines() {
        let line = match line {
            Ok(line) => line,
            Err(error) => {
                eprintln!("error: cannot read stdin: {error}");
                return ExitCode::from(1);
            }
        };
        if line.trim().is_empty() {
            continue;
        }
        let response = match mcp::handle_line(&mut state, &line) {
            Some(response) => response,
            // Уведомление: отвечать не на что.
            None => continue,
        };
        // `flush` выталкивает ответ из буфера сразу: иначе он остался бы
        // в памяти программы, а клиент ждал бы его вечно.
        let written = writeln!(output, "{response}").and_then(|()| output.flush());
        match written {
            Ok(()) => {}
            Err(error) => {
                eprintln!("error: cannot write stdout: {error}");
                return ExitCode::from(1);
            }
        }
    }
    ExitCode::SUCCESS
}

/// Читает файл целиком.
fn read_text(path: &Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        // `display()` печатает путь: сам `Path` этого не умеет, потому что
        // путь в системе не обязан быть правильным текстом.
        Err(error) => Err(format!("cannot read '{}': {error}", path.display())),
    }
}

/// Читает и разбирает файл карты.
fn load_map(path: &Path) -> Result<sim::map::Map, String> {
    let text = read_text(path)?;
    match sim::map_text::parse_map(&text) {
        Ok(map) => Ok(map),
        // К ошибке разбора добавляем имя файла, как у сценария.
        Err(message) => Err(format!("{}: {message}", path.display())),
    }
}

/// Читает карту, названную в строке `map` сценария.
///
/// Путь из сценария считается от папки `root`. Программа передаёт пустой
/// путь, то есть текущую папку. Тесты передают корень репозитория:
/// `cargo test` запускает их из папки крейта, а не из корня.
fn load_scenario_map(root: &Path, scenario: &scenario::Scenario) -> Result<sim::map::Map, String> {
    // `join` приставляет путь из сценария к `root`; к пустому `root`
    // он не добавляет ничего.
    load_map(&root.join(&scenario.map_path))
}

/// Читает и разбирает файл сценария.
fn load_scenario(path: &str) -> Result<scenario::Scenario, String> {
    let text = read_text(Path::new(path))?;
    match scenario::parse_scenario(&text) {
        Ok(scenario) => Ok(scenario),
        // К ошибке разбора добавляем имя файла: в ней самой только
        // номер строки.
        Err(message) => Err(format!("{path}: {message}")),
    }
}

/// Две строки итога прогона: сводка и хеш.
fn summary_text(seed: u64, summary: &run::RunSummary) -> String {
    format!(
        "sim v{}, seed {}, ticks {}, units {}\nhash {}",
        sim::SIM_VERSION,
        seed,
        summary.tick.raw(),
        summary.unit_count,
        summary.hash
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Аргументы программы из слов; первым идёт имя самой программы.
    fn arguments(words: &[&str]) -> Vec<String> {
        let mut arguments = vec!["tools".to_string()];
        for word in words {
            arguments.push(word.to_string());
        }
        arguments
    }

    /// Путь к файлу в папке `maps/` в корне репозитория.
    /// `CARGO_MANIFEST_DIR` это папка крейта `tools`, её подставляет
    /// cargo при сборке: тест не зависит от того, откуда его запустили.
    fn map_path(name: &str) -> String {
        format!("{}/../../maps/{name}", env!("CARGO_MANIFEST_DIR"))
    }

    /// Корень репозитория: от него считаются пути в строках `map`.
    fn repository_root() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    /// Сценарий, от которого тесту нужна только строка `map`.
    fn scenario_with_map(map_path: &str) -> scenario::Scenario {
        scenario::Scenario {
            seed: 1,
            ticks: 0,
            map_path: map_path.to_string(),
            units: Vec::new(),
            moves: Vec::new(),
        }
    }

    #[test]
    fn scenario_map_is_read_from_the_root() {
        let scenario = scenario_with_map("maps/example.txt");
        let map = load_scenario_map(&repository_root(), &scenario).expect("карта правильная");
        assert_eq!(map.size_x(), 16);
        assert_eq!(map.size_y(), 8);
        // Клетка стены из рисунка: третья строка сверху, пятый столбец.
        assert!(!map.is_passable(sim::map::CellCoord { x: 4, y: 5 }));
    }

    #[test]
    fn scenario_map_that_does_not_exist_is_named_in_the_error() {
        let scenario = scenario_with_map("maps/no_such_map.txt");
        let root = repository_root();
        let message = match load_scenario_map(&root, &scenario) {
            Ok(map) => panic!("файла нет, а карта прочитана: {map:?}"),
            Err(message) => message,
        };
        let path = root.join("maps/no_such_map.txt");
        assert!(
            message.starts_with(&format!("cannot read '{}': ", path.display())),
            "сообщение: {message}"
        );
    }

    #[test]
    fn scenario_map_that_is_not_a_map_is_named_in_the_error() {
        // Сценарий это не карта: первая же запись ей незнакома.
        let scenario = scenario_with_map("scenarios/two_units.txt");
        let root = repository_root();
        let path = root.join("scenarios/two_units.txt");
        assert_eq!(
            load_scenario_map(&root, &scenario),
            Err(format!("{}: line 7: unknown record 'seed'", path.display()))
        );
    }

    #[test]
    fn every_scenario_of_the_repository_names_a_readable_map() {
        for name in ["two_units.txt", "crossing.txt", "on_example_map.txt"] {
            let path = repository_root().join("scenarios").join(name);
            let path = path.to_string_lossy();
            let scenario = load_scenario(&path).expect("сценарий правильный");
            match load_scenario_map(&repository_root(), &scenario) {
                Ok(_) => {}
                Err(message) => panic!("{name}: {message}"),
            }
        }
    }

    #[test]
    fn map_command_prints_the_size_and_the_picture() {
        let output = execute(&arguments(&["map", &map_path("example.txt")]));
        let expected = "\
map 16 x 8 cells
................
................
....#...........
....#...........
................
....#...........
....#...........
................";
        assert_eq!(output, Ok(expected.to_string()));
    }

    #[test]
    fn map_command_names_a_missing_file() {
        let path = map_path("no_such_map.txt");
        let message = match execute(&arguments(&["map", &path])) {
            Ok(output) => panic!("файла нет, а команда напечатала: {output}"),
            Err(message) => message,
        };
        // Конец сообщения пишет операционная система, он разный
        // на разных платформах: проверяем только начало.
        assert!(
            message.starts_with(&format!("cannot read '{path}': ")),
            "сообщение: {message}"
        );
    }

    #[test]
    fn map_command_names_the_file_with_a_bad_map() {
        // Сценарий это не карта: первая же запись (строка 7, после
        // комментариев) ей незнакома.
        let path = format!(
            "{}/../../scenarios/two_units.txt",
            env!("CARGO_MANIFEST_DIR")
        );
        let output = execute(&arguments(&["map", &path]));
        assert_eq!(
            output,
            Err(format!("{path}: line 7: unknown record 'seed'"))
        );
    }

    #[test]
    fn map_command_without_a_file_prints_usage() {
        assert_eq!(execute(&arguments(&["map"])), Err(USAGE.to_string()));
        assert_eq!(
            execute(&arguments(&["map", "a.txt", "b.txt"])),
            Err(USAGE.to_string())
        );
        assert!(USAGE.contains("tools map <map file>"));
    }
}
