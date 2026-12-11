//! Тест детерминизма на сценариях репозитория.
//!
//! Детерминизм значит: один и тот же сценарий даёт один и тот же мир,
//! сколько бы раз и на какой бы машине его ни прогнали. На этом стоят
//! реплеи и будущая сетевая игра, поэтому проверяется это автоматически.
//!
//! Способ простой. Для каждого сценария из папки `scenarios/` здесь
//! записан хеш, который должен получиться. `cargo test` запускается в CI
//! на macOS (ARM), Linux и Windows (x86-64), в отладочной и в выпускной
//! сборке. Если каждая система сошлась с одним и тем же числом, значит,
//! они сошлись и между собой.
//!
//! Числа в таблице это эталоны: они меняются только с согласия автора,
//! обычно вместе с `SIM_VERSION`, когда меняются правила симуляции.
//!
//! В модуле только тесты, в программу он не попадает.

use crate::run::run_scenario;
use crate::scenario::{Scenario, parse_scenario};
use sim::hash::WorldHash;

/// Сценарии репозитория и хеши, которые они должны давать.
const REFERENCE_HASHES: [(&str, u64); 2] = [
    // Тот же мир, что в тесте `reference_hash_with_commands` в `sim`.
    ("two_units.txt", 0x272f_351e_c5f6_db8d),
    // Посчитан самой программой (macOS, ARM) в шаге 2.11,
    // пересчитан в шаге 4.3 (карта вошла в хеш). Независимой
    // сверки нет: число подтверждается тем, что его дают все три системы
    // в обеих сборках.
    ("crossing.txt", 0xe949_97ca_b471_5962),
];

/// Папка `scenarios/` в корне репозитория. `CARGO_MANIFEST_DIR` это
/// папка крейта `tools`, от неё два уровня вверх.
fn scenarios_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenarios")
}

/// Читает и разбирает сценарий из папки `scenarios/`.
fn load(file_name: &str) -> Scenario {
    let path = scenarios_dir().join(file_name);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) => panic!("не читается {}: {error}", path.display()),
    };
    match parse_scenario(&text) {
        Ok(scenario) => scenario,
        Err(message) => panic!("{file_name}: {message}"),
    }
}

#[test]
fn every_scenario_gives_its_reference_hash_twice() {
    for (file_name, expected) in REFERENCE_HASHES {
        let scenario = load(file_name);

        let first = run_scenario(&scenario);
        let second = run_scenario(&scenario);
        // Два прогона в одной программе: ловит состояние вне мира
        // и порядок обхода, который меняется от запуска к запуску.
        assert_eq!(first, second, "{file_name}: два прогона разошлись");
        // Сверка с числом из таблицы: ловит разницу между машинами
        // и сборками.
        assert_eq!(
            first.hash,
            WorldHash::from_raw(expected),
            "{file_name}: хеш не равен эталону"
        );
    }
}

#[test]
fn every_scenario_file_is_in_the_table() {
    let entries = match std::fs::read_dir(scenarios_dir()) {
        Ok(entries) => entries,
        Err(error) => panic!("не читается папка scenarios: {error}"),
    };

    let mut file_count = 0;
    for entry in entries {
        let entry = entry.expect("запись папки читается");
        let file_name = entry.file_name();
        let file_name = file_name.to_string_lossy();
        if !file_name.ends_with(".txt") {
            continue;
        }
        file_count += 1;

        let mut in_table = false;
        for (table_name, _) in REFERENCE_HASHES {
            if table_name == file_name {
                in_table = true;
            }
        }
        assert!(
            in_table,
            "сценарий {file_name} есть в папке, но его нет в REFERENCE_HASHES"
        );
    }

    // Каждый файл есть в таблице, и файлов столько же, сколько строк:
    // значит, и каждая строка таблицы указывает на свой файл.
    assert_eq!(file_count, REFERENCE_HASHES.len());
}

#[test]
fn crossing_scenario_is_long_and_all_its_moves_come_due() {
    let scenario = load("crossing.txt");
    assert_eq!(scenario.ticks, 600);
    assert_eq!(scenario.units.len(), 8);
    assert!(scenario.moves.len() >= 20);
    for scenario_move in &scenario.moves {
        assert!(scenario_move.tick.raw() < scenario.ticks);
    }
}
