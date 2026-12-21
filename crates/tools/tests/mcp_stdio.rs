//! Проверка MCP-сервера как программы: запускаем собранный `tools mcp`,
//! пишем запросы в его stdin и читаем ответы из stdout.
//!
//! Логику ответов проверяют тесты в `src/mcp.rs`. Здесь проверяется то,
//! чего они не видят: цикл чтения в `main.rs`, одна строка на ответ,
//! завершение, когда ввод закрыт.
//!
//! Файл лежит в папке `tests/`: такие тесты cargo собирает отдельной
//! программой и перед ними собирает сам `tools`.

use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn server_answers_requests_line_by_line_and_exits_when_input_ends() {
    // `CARGO_BIN_EXE_tools` это путь к собранной программе `tools`,
    // его подставляет cargo при сборке теста.
    let mut server = Command::new(env!("CARGO_BIN_EXE_tools"))
        .arg("mcp")
        // `piped` даёт тесту концы потоков дочерней программы.
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("программа tools запускается");

    let initialize = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-11-25",
            "capabilities": {},
            "clientInfo": { "name": "test", "version": "1.0.0" },
        },
    });
    let initialized = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    let status = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": { "name": "status", "arguments": {} },
    });
    // Пустая строка между запросами: сервер обязан её пропустить.
    let input = format!("{initialize}\n{initialized}\n\n{status}\n");

    // `take` забирает stdin у `server`. В конце блока он уничтожается,
    // и ввод сервера закрывается: это сигнал завершиться.
    {
        let mut stdin = server.stdin.take().expect("stdin открыт");
        stdin.write_all(input.as_bytes()).expect("запись в stdin");
    }

    let output = server.wait_with_output().expect("сервер завершился");
    assert!(output.status.success(), "код выхода: {:?}", output.status);
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");

    let stdout = String::from_utf8(output.stdout).expect("ответы это UTF-8");
    let lines: Vec<&str> = stdout.lines().collect();
    // Три сообщения на входе, но уведомление остаётся без ответа.
    assert_eq!(lines.len(), 2, "вывод сервера: {stdout}");

    let first: Value = serde_json::from_str(lines[0]).expect("первая строка это JSON");
    assert_eq!(first["id"], 1);
    assert_eq!(first["result"]["protocolVersion"], "2025-11-25");

    let second: Value = serde_json::from_str(lines[1]).expect("вторая строка это JSON");
    assert_eq!(second["id"], 2);
    assert_eq!(
        second["result"]["content"][0]["text"],
        format!("sim v{}, no world loaded", sim::SIM_VERSION)
    );
}

#[test]
fn scenario_loaded_and_advanced_through_the_program_gives_the_reference_hash() {
    // Критерий вехи на собранной программе: тот же хеш, что печатает
    // `tools run scenarios/two_units.txt`.
    let mut server = Command::new(env!("CARGO_BIN_EXE_tools"))
        .arg("mcp")
        // Пути в запросах считаются от текущей папки сервера. Ставим её
        // в корень репозитория: `cargo test` запускает тест из папки крейта.
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("программа tools запускается");

    let load = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": "load_scenario",
            "arguments": { "path": "scenarios/two_units.txt" },
        },
    });
    let advance = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": { "name": "advance", "arguments": { "ticks": 10 } },
    });
    let input = format!("{load}\n{advance}\n");
    {
        let mut stdin = server.stdin.take().expect("stdin открыт");
        stdin.write_all(input.as_bytes()).expect("запись в stdin");
    }

    let output = server.wait_with_output().expect("сервер завершился");
    assert!(output.status.success(), "код выхода: {:?}", output.status);
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");

    let stdout = String::from_utf8(output.stdout).expect("ответы это UTF-8");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 2, "вывод сервера: {stdout}");

    let loaded: Value = serde_json::from_str(lines[0]).expect("первая строка это JSON");
    assert_eq!(loaded["result"]["isError"], false, "ответ: {loaded}");

    let advanced: Value = serde_json::from_str(lines[1]).expect("вторая строка это JSON");
    assert_eq!(
        advanced["result"]["content"][0]["text"],
        "tick 10, units 2\nhash d2b1a6800a335a05"
    );
}
