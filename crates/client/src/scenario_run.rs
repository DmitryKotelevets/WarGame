//! Прогон сценария в окне: `cargo run -p client -- scenarios/vehicles.txt`.
//!
//! Сценарий это тот же файл, который прогоняет `tools run` и на котором
//! стоят эталонные хеши (`crates/scenario`). Здесь он нужен, чтобы
//! увидеть глазами то, что тесты проверяют числами: как едет группа,
//! как разворачивается техника, где кто-то застрял.
//!
//! Мир строит `scenario::run::build_world`, та же функция, что у `tools`
//! и MCP-сервера. Поэтому, пока игрок не вмешался, мир клиента на каждом
//! тике совпадает с миром прогона без окна, и хеш на последнем тике равен
//! эталонному.
//!
//! На последнем тике сценария игра сама встаёт на паузу (`ScenarioRun::hold`
//! и `simulation::advance`), и оверлей показывает хеш. После этого прогон
//! можно продолжить: пробел или шаг снимают остановку (`release_hold`).
//!
//! Приказы мышью не запрещены: можно довести прогон до интересного места
//! и вмешаться. Но хеш после этого с эталоном уже не сойдётся, поэтому
//! первый приказ поднимает `ScenarioRun::modified`, и оверлей об этом
//! пишет.
//!
//! Реплеи (файлы со строками `version` и `hash`) здесь не читаются:
//! просмотр реплеев это шаг 18.5.

use bevy::prelude::*;
use scenario::parse::Scenario;
use sim::hash::WorldHash;
use sim::map::Map;
use std::path::Path;

/// Прогон сценария. Ресурс есть, только если клиент запущен с файлом
/// сценария; системы берут его как `Option`.
#[derive(Resource, Clone, PartialEq, Eq, Debug)]
pub struct ScenarioRun {
    /// Путь к файлу, как он набран в командной строке. Для оверлея.
    pub path: String,
    /// Сколько тиков в сценарии: на этом тике прогон останавливается.
    pub ticks: u32,
    /// Остановка на последнем тике: пока флаг поднят, `advance` шагов
    /// не делает. Одной паузы времени мало: на скорости 8x в одном кадре
    /// идёт несколько запусков `FixedUpdate`, и оставшиеся запуски кадра
    /// проскочили бы конец сценария.
    pub hold: bool,
    /// Игрок отдал хотя бы один приказ: мир уже не тот, что у прогона
    /// без окна.
    pub modified: bool,
}

/// Прогон, который ещё не начался.
pub fn new_scenario_run(path: &str, scenario: &Scenario) -> ScenarioRun {
    ScenarioRun {
        path: path.to_string(),
        ticks: scenario.ticks,
        hold: false,
        modified: false,
    }
}

/// Путь к сценарию из аргументов программы. `args` без имени самой
/// программы. `None`: аргументов нет, обычная игра.
pub fn scenario_path_from_args(args: &[String]) -> Result<Option<String>, String> {
    match args.len() {
        0 => Ok(None),
        // `clone`: аргумент остаётся у вызывающего, а путь уходит в ресурс.
        1 => Ok(Some(args[0].clone())),
        _ => Err("usage: client [scenario file]".to_string()),
    }
}

/// Читает сценарий и карту, которую он называет строкой `map`. Оба пути
/// считаются от папки `root`: программа передаёт пустой путь (текущая
/// папка, то есть корень репозитория), тесты передают корень сами.
pub fn load(root: &Path, path: &str) -> Result<(Scenario, Map), String> {
    let full_path = root.join(path);
    let scenario = scenario::files::load_scenario(&full_path.to_string_lossy())?;
    let map = scenario::files::load_scenario_map(root, &scenario)?;
    Ok((scenario, map))
}

/// Строки оверлея про сценарий, без перевода строки в конце.
///
/// `hash` передаётся, только когда время стоит: на ходу хеш не считается
/// и не показывается (см. `overlay.rs`).
pub fn scenario_lines(run: &ScenarioRun, tick: u32, hash: Option<WorldHash>) -> String {
    let mut text = format!("Scenario: {}", run.path);

    if tick < run.ticks {
        text.push_str(&format!("\nScenario tick: {tick} of {}", run.ticks));
    } else {
        // Тик может быть и больше: после остановки прогон продолжили.
        text.push_str(&format!("\nScenario finished at tick {}", run.ticks));
    }
    if run.modified {
        text.push_str("\nModified by player orders");
    }
    if let Some(hash) = hash {
        text.push_str(&format!("\nHash: {hash}"));
    }

    text
}

/// Снимает остановку последнего тика, когда игрок сам пустил время:
/// снял паузу или нажал шаг. Работает каждый кадр после
/// `simulation::controls`, которая эти клавиши и обрабатывает.
///
/// В кадре самой остановки время уже на паузе (её поставил `advance`
/// раньше в этом кадре), поэтому флаг здесь не снимается.
pub fn release_hold(
    keys: Res<ButtonInput<KeyCode>>,
    virtual_time: Res<Time<Virtual>>,
    run: Option<ResMut<ScenarioRun>>,
) {
    let mut run = match run {
        Some(run) => run,
        // Обычная игра без сценария.
        None => return,
    };
    if !run.hold {
        return;
    }
    if !virtual_time.is_paused() || keys.just_pressed(KeyCode::Period) {
        run.hold = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::{SimWorld, advance, controls};
    use bevy::time::TimeUpdateStrategy;
    use std::path::PathBuf;

    /// Корень репозитория: `cargo test` запускает тесты из папки крейта.
    fn repository_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    fn run_of(ticks: u32) -> ScenarioRun {
        ScenarioRun {
            path: "scenarios/some.txt".to_string(),
            ticks,
            hold: false,
            modified: false,
        }
    }

    #[test]
    fn no_arguments_mean_the_usual_game() {
        assert_eq!(scenario_path_from_args(&[]), Ok(None));
    }

    #[test]
    fn one_argument_is_the_scenario_path() {
        let args = ["scenarios/vehicles.txt".to_string()];
        assert_eq!(
            scenario_path_from_args(&args),
            Ok(Some("scenarios/vehicles.txt".to_string()))
        );
    }

    #[test]
    fn two_arguments_are_an_error_with_the_usage() {
        let args = ["a.txt".to_string(), "b.txt".to_string()];
        assert_eq!(
            scenario_path_from_args(&args),
            Err("usage: client [scenario file]".to_string())
        );
    }

    #[test]
    fn load_reads_the_scenario_and_its_map() {
        let (scenario, map) =
            load(&repository_root(), "scenarios/vehicles.txt").expect("сценарий из репозитория");
        assert_eq!(scenario.units.len(), 20);
        assert_eq!(scenario.ticks, 1300);
        assert_eq!(scenario.map_path, "maps/flat_64.txt");
        assert_eq!(map.size_x(), 64);
        assert_eq!(map.size_y(), 64);
    }

    #[test]
    fn hills_scenario_loads_and_runs_to_the_end() {
        // Сценарий для показа наклона техники (шаг 6.5.4): клиент его
        // читает и доводит до последнего тика. Хеш сверяет `scenario`.
        let (scenario, map) =
            load(&repository_root(), "scenarios/hills.txt").expect("сценарий из репозитория");
        assert_eq!(scenario.units.len(), 8);
        assert_eq!(scenario.map_path, "maps/field.txt");
        let summary = scenario::run::run_scenario(&scenario, &map);
        assert_eq!(summary.tick.raw(), 600);
    }

    #[test]
    fn load_names_the_file_in_its_errors() {
        let root = repository_root();
        let message = load(&root, "scenarios/no_such.txt").expect_err("файла нет");
        assert!(message.contains("scenarios/no_such.txt"), "{message}");
        assert!(message.starts_with("cannot read '"), "{message}");

        // Карта это не сценарий: первая же запись ему незнакома.
        let message = load(&root, "maps/flat_64.txt").expect_err("это не сценарий");
        assert!(message.contains("maps/flat_64.txt: line "), "{message}");
    }

    #[test]
    fn client_world_gives_the_hash_of_the_headless_run() {
        let (scenario, map) =
            load(&repository_root(), "scenarios/two_units.txt").expect("сценарий из репозитория");
        let expected = scenario::run::run_scenario(&scenario, &map);

        // Так же мир строит `main.rs`.
        let mut world = scenario::run::build_world(&scenario, map);
        for _ in 0..scenario.ticks {
            world.step();
        }
        assert_eq!(world.hash(), expected.hash);
        // Эталон из `crates/scenario/src/determinism.rs`.
        assert_eq!(world.hash().to_string(), "a13705726ed758f4");
    }

    #[test]
    fn lines_of_a_run_in_progress() {
        assert_eq!(
            scenario_lines(&run_of(1300), 412, None),
            "Scenario: scenarios/some.txt\nScenario tick: 412 of 1300"
        );
    }

    #[test]
    fn lines_of_a_finished_run_with_the_hash() {
        let hash = Some(WorldHash::from_raw(0xf7ed_cf73_7fbf_424d));
        assert_eq!(
            scenario_lines(&run_of(1300), 1300, hash),
            "Scenario: scenarios/some.txt\n\
             Scenario finished at tick 1300\n\
             Hash: f7edcf737fbf424d"
        );
        // Прогон продолжили после остановки: он всё равно закончен.
        assert_eq!(
            scenario_lines(&run_of(1300), 1350, None),
            "Scenario: scenarios/some.txt\nScenario finished at tick 1300"
        );
    }

    #[test]
    fn lines_of_a_modified_run() {
        let mut run = run_of(1300);
        run.modified = true;
        let hash = Some(WorldHash::from_raw(0xff));
        assert_eq!(
            scenario_lines(&run, 5, hash),
            "Scenario: scenarios/some.txt\n\
             Scenario tick: 5 of 1300\n\
             Modified by player orders\n\
             Hash: 00000000000000ff"
        );
    }

    /// Приложение без окна, как в тестах `simulation.rs`, но со сценарием
    /// на `ticks` тиков: кадр длится ровно один тик.
    fn test_app(ticks: u32) -> App {
        let tick_time = Time::<Fixed>::from_hz(f64::from(sim::TICKS_PER_SECOND));
        let frame_time = TimeUpdateStrategy::ManualDuration(tick_time.timestep());
        let world = sim::world::World::new(1, Map::new(8, 8));

        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(tick_time)
            .insert_resource(frame_time)
            .insert_resource(SimWorld { world })
            .insert_resource(run_of(ticks))
            .init_resource::<ButtonInput<KeyCode>>()
            .add_systems(FixedUpdate, advance)
            .add_systems(Update, (controls, release_hold).chain());
        app
    }

    fn tick_of(app: &App) -> u32 {
        app.world().resource::<SimWorld>().world.tick.raw()
    }

    fn paused(app: &App) -> bool {
        app.world().resource::<Time<Virtual>>().is_paused()
    }

    fn hold(app: &App) -> bool {
        app.world().resource::<ScenarioRun>().hold
    }

    /// Кадр, в котором нажата клавиша (как в тестах `simulation.rs`).
    fn frame_with_key(app: &mut App, key: KeyCode) {
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(key);
        app.update();
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.release(key);
        keys.clear();
    }

    #[test]
    fn run_stops_exactly_on_the_last_tick_even_at_full_speed() {
        let mut app = test_app(10);
        // Первый кадр Bevy только запоминает начало отсчёта времени.
        app.update();
        // Скорость 8x: за кадр идёт около восьми запусков `FixedUpdate`
        // (ровно восемь или семь, зависит от округления времени), так
        // что конец сценария приходится на середину кадра.
        app.world_mut()
            .resource_mut::<Time<Virtual>>()
            .set_relative_speed(8.0);
        app.update();
        let after_first_frame = tick_of(&app);
        assert!(after_first_frame > 1, "за кадр прошло несколько тиков");
        assert!(after_first_frame < 10);
        assert!(!paused(&app));

        // Во втором кадре запусков хватило бы до тика 14 или дальше,
        // но мир встал ровно на десятом.
        app.update();
        assert_eq!(tick_of(&app), 10);
        assert!(paused(&app));
        assert!(hold(&app));

        // Дальше мир стоит.
        app.update();
        app.update();
        assert_eq!(tick_of(&app), 10);
    }

    #[test]
    fn space_after_the_stop_continues_the_run_without_a_second_stop() {
        let mut app = test_app(3);
        app.update();
        for _ in 0..5 {
            app.update();
        }
        assert_eq!(tick_of(&app), 3);
        assert!(paused(&app));

        frame_with_key(&mut app, KeyCode::Space);
        assert!(!paused(&app));
        assert!(!hold(&app));
        for _ in 0..4 {
            app.update();
        }
        assert_eq!(tick_of(&app), 7);
        assert!(!paused(&app));
    }

    #[test]
    fn period_after_the_stop_makes_exactly_one_step() {
        let mut app = test_app(3);
        app.update();
        for _ in 0..5 {
            app.update();
        }
        assert_eq!(tick_of(&app), 3);

        // Шаг виден на следующем кадре после нажатия, и только на нём.
        frame_with_key(&mut app, KeyCode::Period);
        assert_eq!(tick_of(&app), 3);
        app.update();
        assert_eq!(tick_of(&app), 4);
        app.update();
        assert_eq!(tick_of(&app), 4);
        assert!(paused(&app));
    }

    #[test]
    fn manual_pause_before_the_end_does_not_raise_the_hold() {
        let mut app = test_app(100);
        app.update();
        app.update();
        frame_with_key(&mut app, KeyCode::Space);
        assert!(paused(&app));
        assert!(!hold(&app));
    }
}
