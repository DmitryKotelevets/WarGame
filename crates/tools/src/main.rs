//! Инструменты без окна: запуск сценариев, позже реплеи и MCP-сервер.
//!
//! Сейчас команда одна:
//!
//! ```text
//! cargo run -p tools -- run scenarios/two_units.txt
//! ```
//!
//! Она читает сценарий (формат описан в `scenario.rs`), прогоняет
//! симуляцию (`run.rs`) и печатает две строки: сводку и хеш мира.
//! Ошибка печатается в поток ошибок, программа завершается с кодом 1:
//! так скрипт или CI отличит неудачу от успеха, не читая текст.
//!
//! Этот файл только связывает программу с внешним миром: аргументы,
//! файл, печать. Вся логика лежит в двух модулях рядом и покрыта тестами.

// Только тесты, поэтому модуль собирается лишь при `cargo test`.
#[cfg(test)]
mod determinism;
mod run;
mod scenario;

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

/// Выполняет команду из аргументов. Возвращает текст для печати
/// или сообщение об ошибке.
fn execute(arguments: &[String]) -> Result<String, String> {
    if arguments.len() != 3 || arguments[1] != "run" {
        return Err("usage: tools run <scenario file>".to_string());
    }
    let path = &arguments[2];

    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) => return Err(format!("cannot read '{path}': {error}")),
    };
    let scenario = match scenario::parse_scenario(&text) {
        Ok(scenario) => scenario,
        // К ошибке разбора добавляем имя файла: в ней самой только
        // номер строки.
        Err(message) => return Err(format!("{path}: {message}")),
    };

    let summary = run::run_scenario(&scenario);

    Ok(format!(
        "sim v{}, seed {}, ticks {}, units {}\nhash {}",
        sim::SIM_VERSION,
        scenario.seed,
        summary.tick.raw(),
        summary.unit_count,
        summary.hash
    ))
}
