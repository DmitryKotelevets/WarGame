//! Чтение файлов с диска: текст, карта, сценарий.
//!
//! Симуляция файлов не читает, а разбор сценария и карты получает
//! готовый текст. Здесь то единственное место крейта, где открываются
//! файлы для чтения; им пользуются и команды программы `tools`,
//! и её MCP-сервер. К ошибке разбора здесь добавляется имя файла:
//! в ней самой только номер строки.

use crate::parse::{Scenario, parse_scenario};
use sim::map::Map;
use std::path::Path;

/// Читает файл целиком.
pub fn read_text(path: &Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        // `display()` печатает путь: сам `Path` этого не умеет, потому что
        // путь в системе не обязан быть правильным текстом.
        Err(error) => Err(format!("cannot read '{}': {error}", path.display())),
    }
}

/// Читает и разбирает файл карты.
pub fn load_map(path: &Path) -> Result<Map, String> {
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
pub fn load_scenario_map(root: &Path, scenario: &Scenario) -> Result<Map, String> {
    // `join` приставляет путь из сценария к `root`; к пустому `root`
    // он не добавляет ничего.
    load_map(&root.join(&scenario.map_path))
}

/// Читает и разбирает файл сценария.
pub fn load_scenario(path: &str) -> Result<Scenario, String> {
    let text = read_text(Path::new(path))?;
    match parse_scenario(&text) {
        Ok(scenario) => Ok(scenario),
        // К ошибке разбора добавляем имя файла: в ней самой только
        // номер строки.
        Err(message) => Err(format!("{path}: {message}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// Корень репозитория: от него считаются пути в строках `map`.
    fn repository_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    /// Сценарий, от которого тесту нужна только строка `map`.
    fn scenario_with_map(map_path: &str) -> Scenario {
        Scenario {
            seed: 1,
            ticks: 0,
            map_path: map_path.to_string(),
            has_armor: false,
            has_squads: false,
            units: Vec::new(),
            orders: Vec::new(),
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
}
