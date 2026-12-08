//! Инструменты без окна: запуск сценариев и реплеев, позже MCP-сервер.
//!
//! Команд три:
//!
//! ```text
//! cargo run -p tools -- run scenarios/two_units.txt
//! cargo run -p tools -- record scenarios/two_units.txt two_units.replay
//! cargo run -p tools -- replay two_units.replay
//! ```
//!
//! `run` читает сценарий (формат описан в `scenario.rs`), прогоняет
//! симуляцию (`run.rs`) и печатает две строки: сводку и хеш мира.
//! `record` делает то же и записывает реплей (`replay.rs`). `replay`
//! прогоняет реплей заново и сверяет хеш с записанным.
//!
//! Ошибка печатается в поток ошибок, программа завершается с кодом 1:
//! так скрипт или CI отличит неудачу от успеха, не читая текст.
//!
//! Этот файл только связывает программу с внешним миром: аргументы,
//! файлы, печать. Вся логика лежит в модулях рядом и покрыта тестами.

// Только тесты, поэтому модуль собирается лишь при `cargo test`.
#[cfg(test)]
mod determinism;
mod replay;
mod run;
mod scenario;

// `Write` даёт файлу метод `write_all`.
use std::io::Write;
use std::process::ExitCode;

fn main() -> ExitCode {
    // Первый аргумент это имя самой программы, дальше то, что набрал
    // пользователь.
    let arguments: Vec<String> = std::env::args().collect();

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
                     tools replay <replay file>";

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
    Err(USAGE.to_string())
}

/// `tools run`: прогон сценария.
fn run_command(scenario_path: &str) -> Result<String, String> {
    let scenario = load_scenario(scenario_path)?;
    let summary = run::run_scenario(&scenario);
    Ok(summary_text(scenario.seed, &summary))
}

/// `tools record`: прогон сценария и запись реплея в новый файл.
fn record_command(scenario_path: &str, replay_path: &str) -> Result<String, String> {
    let scenario = load_scenario(scenario_path)?;
    // Сводка считается тем же прогоном, что и `tools run`. Реплей
    // прогоняет сценарий ещё раз сам: два прогона обязаны сойтись.
    let summary = run::run_scenario(&scenario);
    let seed = scenario.seed;
    let replay = replay::record(scenario);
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
    let text = read_text(replay_path)?;
    let replay = match replay::parse_replay(&text) {
        Ok(replay) => replay,
        Err(message) => return Err(format!("{replay_path}: {message}")),
    };
    let summary = match replay::check_replay(&replay) {
        Ok(summary) => summary,
        Err(message) => return Err(format!("{replay_path}: {message}")),
    };
    Ok(format!(
        "{}\nreplay ok",
        summary_text(replay.scenario.seed, &summary)
    ))
}

/// Читает файл целиком.
fn read_text(path: &str) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) => Err(format!("cannot read '{path}': {error}")),
    }
}

/// Читает и разбирает файл сценария.
fn load_scenario(path: &str) -> Result<scenario::Scenario, String> {
    let text = read_text(path)?;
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
