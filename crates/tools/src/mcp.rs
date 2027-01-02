//! MCP-сервер: агент работает с симуляцией вызовами инструментов.
//!
//! MCP (Model Context Protocol) это способ дать агенту инструменты.
//! Клиент (Claude Code) запускает `tools mcp` как дочернюю программу
//! и пишет ей в stdin запросы JSON-RPC 2.0, по одному в строке. Сервер
//! отвечает в stdout, тоже по одному сообщению в строке.
//!
//! Здесь вся логика сервера и никакого ввода-вывода: `handle_line`
//! получает строку запроса и возвращает строку ответа. Читает stdin
//! и печатает `main.rs`. Поэтому сервер проверяется обычными тестами.
//!
//! Состояние между вызовами лежит в `ServerState`: мир живёт в памяти,
//! пока работает программа, и агент может продвинуть его на несколько
//! тиков, посмотреть и продвинуть ещё.
//!
//! В этом файле протокол, список инструментов и выбор инструмента
//! по имени. Сами инструменты лежат рядом: загрузка и шаги
//! в `mcp_tools.rs`, приказы в `mcp_orders.rs`, чтение мира и журнала
//! событий в `mcp_read.rs`.
//!
//! Протокол написан вручную поверх `serde_json`, по ревизии MCP
//! 2025-11-25 (с рукопожатием `initialize`). Нам нужны четыре метода,
//! а готовый SDK принёс бы асинхронность и макросы. Запросы обслуживаются
//! строго по одному, сам сервер запросов клиенту не шлёт.
//!
//! Два вида ошибок, как требует MCP. Плохой запрос (не JSON, неизвестный
//! метод, неизвестный инструмент) это ошибка JSON-RPC. Неудача самого
//! инструмента это обычный ответ с `isError: true`.

use crate::mcp_orders;
use crate::mcp_read;
use crate::mcp_tools;
use serde_json::{Value, json};
use sim::event::WorldEvent;
use sim::hash::WorldHash;
use sim::tick::Tick;
use sim::world::World;
use std::path::PathBuf;

/// Ревизия MCP, по которой написан сервер. Клиенту с другой ревизией
/// сервер по правилам отвечает своей, а клиент решает, годится ли она.
const PROTOCOL_VERSION: &str = "2025-11-25";

/// Имя сервера в ответе на `initialize`.
const SERVER_NAME: &str = "wargame-tools";

// Коды ошибок из спецификации JSON-RPC 2.0.
/// Строка не является JSON.
const PARSE_ERROR: i64 = -32700;
/// JSON правильный, но это не запрос JSON-RPC.
const INVALID_REQUEST: i64 = -32600;
/// Метод серверу незнаком.
const METHOD_NOT_FOUND: i64 = -32601;
/// Параметры метода не годятся; этим же кодом MCP велит отвечать
/// на вызов неизвестного инструмента.
const INVALID_PARAMS: i64 = -32602;

/// Всё, что сервер помнит между вызовами.
pub struct ServerState {
    /// Мир, с которым работает агент. `None`, пока сценарий не загружен:
    /// мира без карты не бывает, а карту называет сценарий.
    pub world: Option<World>,
    /// Папка, от которой считаются пути к сценариям, реплеям и картам.
    /// У программы она пустая, то есть это текущая папка. Тесты ставят
    /// сюда корень репозитория: `cargo test` запускает их из папки крейта.
    pub root: PathBuf,
    /// Что должно получиться, если мир загружен из реплея. `None` для
    /// сценария и для реплея, записанного другой версией симуляции.
    pub replay_check: Option<ReplayCheck>,
    /// Все события с загрузки мира, по порядку. Мир помнит только события
    /// последнего тика, поэтому `advance` переписывает их сюда после
    /// каждого шага. Предела нет: событие занимает около 60 байт.
    pub event_log: Vec<LoggedEvent>,
}

/// Событие вместе с тиком, на котором оно случилось.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LoggedEvent {
    /// Тик, который считался, а не тик мира после шага: приказ `at 117`
    /// и выстрел, сделанный по нему сразу, стоят под одним номером.
    pub tick: Tick,
    pub event: WorldEvent,
}

/// Обещание реплея: на этом тике у мира должен быть этот хеш.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ReplayCheck {
    pub tick: Tick,
    pub hash: WorldHash,
}

impl ServerState {
    /// Состояние только что запущенного сервера: мира ещё нет.
    pub fn new() -> ServerState {
        ServerState {
            world: None,
            root: PathBuf::new(),
            replay_check: None,
            event_log: Vec::new(),
        }
    }
}

/// Обрабатывает одну строку от клиента.
///
/// Возвращает строку ответа без перевода строки в конце или `None`,
/// если отвечать не на что: уведомление (сообщение без `id`) ответа
/// не получает никогда.
///
/// Состояние передаётся изменяемым: инструменты следующих шагов
/// (загрузка, продвижение) будут менять мир.
pub fn handle_line(state: &mut ServerState, line: &str) -> Option<String> {
    let message: Value = match serde_json::from_str(line) {
        Ok(message) => message,
        Err(error) => {
            // Раз строка не разобрана, `id` запроса неизвестен:
            // по правилам JSON-RPC в ответе стоит `null`.
            let response =
                error_response(&Value::Null, PARSE_ERROR, &format!("Parse error: {error}"));
            return Some(response.to_string());
        }
    };

    // `to_string` у `Value` пишет JSON в одну строку: переводы строк
    // внутри текстов он заменяет на `\n`, поэтому сообщение не разорвётся.
    handle_message(state, &message).map(|response| response.to_string())
}

/// Обрабатывает разобранное сообщение. `None` означает «не отвечать».
fn handle_message(state: &mut ServerState, message: &Value) -> Option<Value> {
    // `get` у `Value` возвращает поле объекта; у числа, строки или
    // списка полей нет, и он возвращает `None`.
    let id = message.get("id");

    // В ответе на негодный запрос `id` повторяется, только если он
    // похож на настоящий (число или строка), иначе `null`.
    let null = Value::Null;
    let reply_id = match id {
        Some(id) if id.is_number() || id.is_string() => id,
        Some(_) | None => &null,
    };

    let version = message.get("jsonrpc").and_then(Value::as_str);
    if version != Some("2.0") {
        return Some(error_response(
            reply_id,
            INVALID_REQUEST,
            "Invalid request: 'jsonrpc' must be \"2.0\"",
        ));
    }
    let method = match message.get("method").and_then(Value::as_str) {
        Some(method) => method,
        None => {
            return Some(error_response(
                reply_id,
                INVALID_REQUEST,
                "Invalid request: 'method' is missing",
            ));
        }
    };

    // Сообщение без `id` это уведомление. Клиент шлёт
    // `notifications/initialized` после рукопожатия; делать по нему
    // нечего. Незнакомые уведомления тоже пропускаются молча: ответить
    // на них нельзя даже ошибкой.
    let id = id?;

    let result = match method {
        "initialize" => Ok(initialize_result()),
        // Проверка связи: пустой ответ.
        "ping" => Ok(json!({})),
        "tools/list" => Ok(tools_list_result()),
        "tools/call" => call_tool(state, message.get("params")),
        _ => Err(RpcError {
            code: METHOD_NOT_FOUND,
            message: format!("Method not found: {method}"),
        }),
    };

    match result {
        Ok(result) => Some(json!({ "jsonrpc": "2.0", "id": id, "result": result })),
        Err(error) => Some(error_response(id, error.code, &error.message)),
    }
}

/// Ошибка уровня протокола: уходит клиенту в поле `error`.
struct RpcError {
    code: i64,
    message: String,
}

/// Сообщение JSON-RPC с ошибкой.
fn error_response(id: &Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message },
    })
}

/// Ответ на `initialize`: кто мы и что умеем.
fn initialize_result() -> Value {
    json!({
        "protocolVersion": PROTOCOL_VERSION,
        // Пустой объект `tools` значит «инструменты есть, а уведомлений
        // об изменении их списка не будет».
        "capabilities": { "tools": {} },
        "serverInfo": {
            "name": SERVER_NAME,
            // Версия крейта `tools`, её подставляет cargo при сборке.
            "version": env!("CARGO_PKG_VERSION"),
        },
    })
}

/// Ответ на `tools/list`: описания всех инструментов.
fn tools_list_result() -> Value {
    json!({
        "tools": [
            {
                "name": "status",
                "description": "One-line summary of the server: simulation \
                                version and, if a world is loaded, its tick \
                                and unit count.",
                // Схема аргументов: объект без полей.
                "inputSchema": { "type": "object", "additionalProperties": false },
            },
            {
                "name": "load_scenario",
                "description": "Load a scenario file and build its world at \
                                tick 0: units placed, all orders queued. \
                                Replaces the current world. Does not step.",
                "inputSchema": path_schema("Path to the scenario file, relative to \
                                            the repository root, e.g. \
                                            scenarios/two_units.txt"),
            },
            {
                "name": "load_replay",
                "description": "Load a replay file and build its world at \
                                tick 0, like load_scenario. When advance \
                                reaches the recorded tick, the world hash is \
                                compared with the recorded one.",
                "inputSchema": path_schema("Path to the replay file, relative to \
                                            the repository root"),
            },
            {
                "name": "advance",
                "description": "Step the loaded world forward by a number of \
                                ticks (30 ticks are one second of game time). \
                                Returns the new tick, unit count and world hash.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "ticks": {
                            "type": "integer",
                            "minimum": 1,
                            "maximum": mcp_tools::MAX_ADVANCE_TICKS,
                            "description": "How many ticks to step",
                        },
                    },
                    "required": ["ticks"],
                    "additionalProperties": false,
                },
            },
            {
                "name": "world_state",
                "description": "Text dump of the loaded world: tick, hash, \
                                rng state, map size, one line per unit \
                                (position, cell, what it is doing), queued \
                                orders and pending path requests.",
                "inputSchema": { "type": "object", "additionalProperties": false },
            },
            {
                "name": "unit_state",
                "description": "One unit in detail: exact position, its \
                                cell, cover by side, every point of its path, its path \
                                request and its queued orders.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "index": {
                            "type": "integer",
                            "minimum": 0,
                            "description": "The number after the word 'unit' \
                                            in world_state",
                        },
                    },
                    "required": ["index"],
                    "additionalProperties": false,
                },
            },
            {
                "name": "map_picture",
                "description": "The map drawn with characters, top row is \
                                the largest y: '.' passable, '#' obstacle, \
                                '=' low wall (impassable, but fire goes \
                                over it), '*' bushes (passable), \
                                'x' vehicle wreck (impassable), \
                                'u' one unit, '2'-'9' several units, '+' ten \
                                or more.",
                "inputSchema": { "type": "object", "additionalProperties": false },
            },
            {
                "name": "hash",
                "description": "Tick and hash of the loaded world. Equal \
                                hashes mean equal worlds.",
                "inputSchema": { "type": "object", "additionalProperties": false },
            },
            {
                "name": "give_orders",
                "description": "Queue orders for units of either side, in the \
                                scenario file format, one per line: \
                                'at <tick> move <unit> <x> <y>', \
                                'at <tick> group <x> <y> <units...>', \
                                'at <tick> attack <target> <units...>', \
                                'at <tick> attack_move <x> <y> <units...>', \
                                'at <tick> stance <defensive|aggressive|\
                                hold_position|hold_fire> <units...>', \
                                'at <tick> face <x> <y> <units...>' (x y is \
                                a direction; put it after a move order of \
                                the same tick, which clears the facing), \
                                'at <tick> spawn <x> <y> [infantry|vehicle|artillery \
                                [first|second]]'. Units are numbers from \
                                world_state, a list may hold ranges: '0 2-4'. \
                                The tick must not be in the past; the current \
                                tick is applied by the next step. If any line \
                                is bad, nothing is queued. Does not step.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "orders": {
                            "type": "string",
                            "description": "Order lines, e.g. \
                                            'at 0 attack_move 50 108 0-9'",
                        },
                    },
                    "required": ["orders"],
                    "additionalProperties": false,
                },
            },
            {
                "name": "events",
                "description": "Shots, hits and deaths of the last ticks: \
                                totals and one line per event, oldest first. \
                                Only the latest lines are listed if there are \
                                too many; the totals always cover all of them.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "ticks": {
                            "type": "integer",
                            "minimum": 1,
                            "description": "How many last ticks to cover",
                        },
                    },
                    "required": ["ticks"],
                    "additionalProperties": false,
                },
            },
        ],
    })
}

/// Схема аргументов инструмента с одним обязательным полем `path`.
fn path_schema(description: &str) -> Value {
    json!({
        "type": "object",
        "properties": {
            "path": { "type": "string", "description": description },
        },
        "required": ["path"],
        "additionalProperties": false,
    })
}

/// `tools/call`: находит инструмент по имени и выполняет его.
fn call_tool(state: &mut ServerState, params: Option<&Value>) -> Result<Value, RpcError> {
    let name = match params
        .and_then(|params| params.get("name"))
        .and_then(Value::as_str)
    {
        Some(name) => name,
        None => {
            return Err(RpcError {
                code: INVALID_PARAMS,
                message: "Invalid params: tool name is missing".to_string(),
            });
        }
    };

    // Клиент вправе не прислать `arguments` вовсе: для инструмента это
    // то же, что пустой объект.
    let no_arguments = json!({});
    let arguments = match params.and_then(|params| params.get("arguments")) {
        Some(arguments) => arguments,
        None => &no_arguments,
    };

    // `Ok` это текст ответа, `Err` это текст неудачи инструмента.
    let outcome = match name {
        "status" => Ok(status_text(state)),
        "load_scenario" => mcp_tools::load_scenario(state, arguments),
        "load_replay" => mcp_tools::load_replay(state, arguments),
        "advance" => mcp_tools::advance(state, arguments),
        "give_orders" => mcp_orders::give_orders(state, arguments),
        "events" => mcp_read::events(state, arguments),
        "world_state" => mcp_read::world_state(state),
        "unit_state" => mcp_read::unit_state(state, arguments),
        "map_picture" => mcp_read::map_picture(state),
        "hash" => mcp_read::hash(state),
        _ => {
            return Err(RpcError {
                code: INVALID_PARAMS,
                message: format!("Unknown tool: {name}"),
            });
        }
    };

    // Неудача инструмента (нет файла, мир не загружен) это не ошибка
    // протокола: запрос был правильный. Она уходит обычным ответом
    // с пометкой `isError`, и агент читает её текст.
    match outcome {
        Ok(text) => Ok(tool_text_result(&text, false)),
        Err(text) => Ok(tool_text_result(&text, true)),
    }
}

/// Ответ инструмента: один кусок текста и признак неудачи.
fn tool_text_result(text: &str, is_error: bool) -> Value {
    json!({
        "content": [ { "type": "text", "text": text } ],
        "isError": is_error,
    })
}

/// Текст инструмента `status`.
fn status_text(state: &ServerState) -> String {
    match &state.world {
        Some(world) => format!(
            "sim v{}, tick {}, units {}",
            sim::SIM_VERSION,
            world.tick.raw(),
            world.units.len()
        ),
        None => format!("sim v{}, no world loaded", sim::SIM_VERSION),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::map::Map;
    use sim::tick::Tick;
    use sim::vec2::Vec2Fixed;

    /// Отправляет запрос и разбирает ответ. Заодно проверяет то, что
    /// обязано быть верным для любого ответа: одна строка, версия 2.0.
    fn request(state: &mut ServerState, message: Value) -> Value {
        let line = match handle_line(state, &message.to_string()) {
            Some(line) => line,
            None => panic!("на запрос {message} нет ответа"),
        };
        parse_response(&line)
    }

    fn parse_response(line: &str) -> Value {
        assert!(!line.contains('\n'), "перевод строки в ответе: {line}");
        let response: Value = serde_json::from_str(line).expect("ответ это JSON");
        assert_eq!(response["jsonrpc"], "2.0");
        response
    }

    /// Запрос `tools/call` для инструмента без аргументов.
    fn call(id: i64, tool: &str) -> Value {
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": { "name": tool, "arguments": {} },
        })
    }

    /// Состояние с миром: два юнита, десять шагов.
    fn state_with_world() -> ServerState {
        let mut world = World::new(7, Map::new(8, 8));
        world.units.spawn(Vec2Fixed::from_ints(1, 1));
        world.units.spawn(Vec2Fixed::from_ints(3, 5));
        for _ in 0..10 {
            world.step();
        }
        let mut state = ServerState::new();
        state.world = Some(world);
        state
    }

    #[test]
    fn initialize_names_the_protocol_and_the_server() {
        let mut state = ServerState::new();
        let response = request(
            &mut state,
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2025-11-25",
                    "capabilities": {},
                    "clientInfo": { "name": "test", "version": "1.0.0" },
                },
            }),
        );
        assert_eq!(response["id"], 1);
        assert_eq!(response["result"]["protocolVersion"], "2025-11-25");
        assert_eq!(response["result"]["capabilities"]["tools"], json!({}));
        assert_eq!(response["result"]["serverInfo"]["name"], "wargame-tools");
        assert!(response["result"]["serverInfo"]["version"].is_string());
        assert!(response.get("error").is_none());
    }

    #[test]
    fn initialize_answers_another_version_with_its_own() {
        // Клиент просит ревизию, которой сервер не знает: по правилам
        // сервер называет свою, а не возвращает ошибку.
        let mut state = ServerState::new();
        let response = request(
            &mut state,
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": { "protocolVersion": "2024-11-05", "capabilities": {} },
            }),
        );
        assert_eq!(response["result"]["protocolVersion"], "2025-11-25");
    }

    #[test]
    fn notifications_get_no_response() {
        let mut state = ServerState::new();
        let initialized = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        assert_eq!(handle_line(&mut state, &initialized.to_string()), None);
        // Незнакомое уведомление тоже остаётся без ответа.
        let unknown = json!({ "jsonrpc": "2.0", "method": "notifications/no_such" });
        assert_eq!(handle_line(&mut state, &unknown.to_string()), None);
    }

    #[test]
    fn ping_gets_an_empty_result() {
        let mut state = ServerState::new();
        let response = request(
            &mut state,
            json!({ "jsonrpc": "2.0", "id": "123", "method": "ping" }),
        );
        assert_eq!(response["id"], "123");
        assert_eq!(response["result"], json!({}));
    }

    #[test]
    fn orders_and_events_are_called_by_name() {
        let mut state = state_with_world();
        let mut call_with = |tool: &str, arguments: Value| {
            let response = request(
                &mut state,
                json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "method": "tools/call",
                    "params": { "name": tool, "arguments": arguments },
                }),
            );
            assert_eq!(response["result"]["isError"], false, "{response}");
            response["result"]["content"][0]["text"].clone()
        };
        assert_eq!(
            call_with("give_orders", json!({ "orders": "at 10 move 0 3 3" })),
            "queued 1 orders, world tick 10"
        );
        assert_eq!(
            call_with("events", json!({ "ticks": 4 })),
            "ticks 6 to 9: shots 0, hits 0, died 0"
        );
    }

    #[test]
    fn tools_list_names_every_tool_with_a_schema() {
        let mut state = ServerState::new();
        let response = request(
            &mut state,
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
        );
        let tools = response["result"]["tools"]
            .as_array()
            .expect("список инструментов");
        let mut names = Vec::new();
        for tool in tools {
            names.push(tool["name"].as_str().expect("имя это строка"));
            assert!(tool["description"].is_string());
            assert_eq!(tool["inputSchema"]["type"], "object");
        }
        assert_eq!(
            names,
            vec![
                "status",
                "load_scenario",
                "load_replay",
                "advance",
                "world_state",
                "unit_state",
                "map_picture",
                "hash",
                "give_orders",
                "events",
            ]
        );
        assert_eq!(tools[5]["inputSchema"]["required"], json!(["index"]));
        // Обязательные аргументы названы в схеме: по ней клиент
        // подсказывает агенту, что передавать.
        assert_eq!(tools[1]["inputSchema"]["required"], json!(["path"]));
        assert_eq!(tools[2]["inputSchema"]["required"], json!(["path"]));
        assert_eq!(tools[3]["inputSchema"]["required"], json!(["ticks"]));
    }

    #[test]
    fn tool_failure_is_a_result_with_is_error_and_not_a_protocol_error() {
        // Мира нет: `advance` выполнить нельзя, но запрос правильный.
        let mut state = ServerState::new();
        let response = request(
            &mut state,
            json!({
                "jsonrpc": "2.0",
                "id": 9,
                "method": "tools/call",
                "params": { "name": "advance", "arguments": { "ticks": 5 } },
            }),
        );
        assert!(response.get("error").is_none());
        assert_eq!(response["result"]["isError"], true);
        assert!(
            response["result"]["content"][0]["text"]
                .as_str()
                .expect("текст")
                .starts_with("no world loaded"),
        );
    }

    #[test]
    fn read_tools_are_reached_by_name() {
        let mut state = state_with_world();
        // Каждый инструмент чтения отвечает своим текстом: по первой
        // строке видно, что вызван именно он.
        let first_lines = [
            ("world_state", format!("sim v{}, tick 10", sim::SIM_VERSION)),
            ("map_picture", "map 8 x 8 cells".to_string()),
            ("hash", "tick 10".to_string()),
        ];
        for (tool, first_line) in &first_lines {
            let response = request(&mut state, call(1, tool));
            assert_eq!(response["result"]["isError"], false, "{tool}");
            let text = response["result"]["content"][0]["text"]
                .as_str()
                .expect("текст");
            assert_eq!(text.lines().next(), Some(first_line.as_str()), "{tool}");
        }

        let response = request(
            &mut state,
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": { "name": "unit_state", "arguments": { "index": 1 } },
            }),
        );
        assert_eq!(response["result"]["isError"], false);
        let text = response["result"]["content"][0]["text"]
            .as_str()
            .expect("текст");
        assert_eq!(text.lines().next(), Some("unit 1 gen 0"));
    }

    #[test]
    fn tools_are_called_with_their_arguments() {
        // Путь от запроса до инструмента и обратно: загрузка и шаги.
        let mut state = ServerState::new();
        state.root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let loaded = request(
            &mut state,
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": {
                    "name": "load_scenario",
                    "arguments": { "path": "scenarios/two_units.txt" },
                },
            }),
        );
        assert_eq!(loaded["result"]["isError"], false);
        let advanced = request(
            &mut state,
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": { "name": "advance", "arguments": { "ticks": 10 } },
            }),
        );
        assert_eq!(advanced["result"]["isError"], false);
        assert_eq!(
            advanced["result"]["content"][0]["text"],
            "tick 10, units 2\nhash bf123d5b4ef88c36"
        );
    }

    #[test]
    fn status_without_a_world_says_so() {
        let mut state = ServerState::new();
        let response = request(&mut state, call(3, "status"));
        assert_eq!(response["id"], 3);
        assert_eq!(response["result"]["isError"], false);
        let content = &response["result"]["content"];
        assert_eq!(content.as_array().expect("список кусков").len(), 1);
        assert_eq!(content[0]["type"], "text");
        assert_eq!(
            content[0]["text"],
            format!("sim v{}, no world loaded", sim::SIM_VERSION)
        );
    }

    #[test]
    fn status_reports_the_world_and_the_world_stays_between_calls() {
        let mut state = state_with_world();
        let expected = format!("sim v{}, tick 10, units 2", sim::SIM_VERSION);

        let first = request(&mut state, call(1, "status"));
        assert_eq!(first["result"]["content"][0]["text"], expected);
        assert_eq!(first["result"]["isError"], false);

        // Между вызовами идут другие запросы; мир никуда не девается.
        request(
            &mut state,
            json!({ "jsonrpc": "2.0", "id": 2, "method": "ping" }),
        );
        let second = request(&mut state, call(3, "status"));
        assert_eq!(second["result"]["content"][0]["text"], expected);

        let world = state.world.as_ref().expect("мир на месте");
        assert_eq!(world.tick, Tick::from_raw(10));
        assert_eq!(world.units.len(), 2);
    }

    #[test]
    fn unknown_method_is_a_protocol_error() {
        let mut state = ServerState::new();
        let response = request(
            &mut state,
            json!({ "jsonrpc": "2.0", "id": 4, "method": "server/discover" }),
        );
        assert_eq!(response["id"], 4);
        assert_eq!(response["error"]["code"], -32601);
        assert_eq!(
            response["error"]["message"],
            "Method not found: server/discover"
        );
        assert!(response.get("result").is_none());
    }

    #[test]
    fn unknown_tool_is_a_protocol_error() {
        let mut state = ServerState::new();
        let response = request(&mut state, call(5, "no_such_tool"));
        assert_eq!(response["id"], 5);
        assert_eq!(response["error"]["code"], -32602);
        assert_eq!(response["error"]["message"], "Unknown tool: no_such_tool");
    }

    #[test]
    fn tool_call_without_a_name_is_a_protocol_error() {
        let mut state = ServerState::new();
        let response = request(
            &mut state,
            json!({ "jsonrpc": "2.0", "id": 6, "method": "tools/call" }),
        );
        assert_eq!(response["error"]["code"], -32602);
    }

    #[test]
    fn text_that_is_not_json_is_a_parse_error() {
        let mut state = ServerState::new();
        let line = handle_line(&mut state, "{ this is not json").expect("ответ с ошибкой");
        let response = parse_response(&line);
        assert_eq!(response["error"]["code"], -32700);
        assert_eq!(response["id"], Value::Null);
    }

    #[test]
    fn json_that_is_not_a_request_is_an_invalid_request() {
        let mut state = ServerState::new();

        // Нет `method`.
        let response = request(&mut state, json!({ "jsonrpc": "2.0", "id": 7 }));
        assert_eq!(response["error"]["code"], -32600);
        assert_eq!(response["id"], 7);

        // Нет `jsonrpc`.
        let response = request(&mut state, json!({ "id": 8, "method": "ping" }));
        assert_eq!(response["error"]["code"], -32600);
        assert_eq!(response["id"], 8);

        // Вовсе не объект: `id` взять неоткуда.
        let response = request(&mut state, json!([1, 2, 3]));
        assert_eq!(response["error"]["code"], -32600);
        assert_eq!(response["id"], Value::Null);
    }

    #[test]
    fn id_comes_back_as_it_was_sent() {
        let mut state = ServerState::new();
        let with_number = request(
            &mut state,
            json!({ "jsonrpc": "2.0", "id": 42, "method": "ping" }),
        );
        assert_eq!(with_number["id"], json!(42));
        let with_text = request(
            &mut state,
            json!({ "jsonrpc": "2.0", "id": "forty-two", "method": "ping" }),
        );
        assert_eq!(with_text["id"], json!("forty-two"));
    }
}
