//! Симуляция внутри клиента: мир, его продвижение и управление временем.
//!
//! Клиент держит один мир `sim::world::World` и вызывает его `step()`
//! из расписания `FixedUpdate`, то есть `sim::TICKS_PER_SECOND` раз
//! в секунду независимо от частоты кадров. Больше нигде в клиенте мир
//! не продвигается.
//!
//! Пауза и скорость здесь не хранятся: они уже есть во времени Bevy.
//! `FixedUpdate` запускается по виртуальному времени (`Time<Virtual>`),
//! поэтому остановить или ускорить это время значит остановить или
//! ускорить симуляцию. Второй экземпляр того же состояния в своём ресурсе
//! мог бы с ним разойтись.
//!
//! На детерминизм это не влияет: время Bevy решает только, когда вызвать
//! `step()`, а не что он сделает.
//!
//! Карту мир получает из файла: его читает `load_map`, а рисует модуль
//! `terrain`. Мир начинается с отряда игрока (пять пехотинцев и шесть
//! единиц техники) и отряда противника напротив (десять и четыре);
//! все стоят. Новых юнитов игрок создаёт из консоли (`console.rs`). Если
//! клиент запущен с файлом
//! сценария, мир вместо этого строится по сценарию (`scenario_run.rs`).
//! Приказы юнитам отдаёт игрок мышью (модуль `orders`), а противнику
//! в обычной игре `bot.rs`.
//!
//! Клавиши временные, до настраиваемых горячих клавиш (шаг 13.4):
//! пробел это пауза, точка это один шаг на паузе, `=` и `-` меняют
//! скорость.

use crate::player::{ENEMY_SIDE, PLAYER_SIDE};
use crate::scenario_run::ScenarioRun;
use bevy::prelude::*;
use sim::game_data::GameData;
use sim::map::Map;
use sim::unit::UnitKind;
use sim::vec2::Vec2Fixed;

/// Сид мира. Пока постоянный: выбор сида появится вместе с настройкой
/// матча (веха 18).
const SEED: u64 = 2026;

/// Файл карты. Путь считается от текущей папки, как в `tools` (решение
/// № 36): клиент запускается из корня репозитория. Пока постоянный:
/// выбор карты появится вместе с настройкой матча (веха 18).
pub const MAP_PATH: &str = "maps/field_big.txt";

/// Обычная скорость: виртуальное время идёт как реальное.
const MIN_SPEED: f32 = 1.0;

/// Самое большое ускорение. Скорости идут удвоением: 1, 2, 4, 8.
/// Степени двойки представимы в `f32` точно, поэтому сравнения
/// и печать скорости не страдают от округления.
const MAX_SPEED: f32 = 8.0;

/// Мир симуляции, единственный на весь клиент.
///
/// Имя типа записано полностью (`sim::world::World`), потому что
/// в `bevy::prelude` есть свой `World`: хранилище самого Bevy.
#[derive(Resource)]
pub struct SimWorld {
    pub world: sim::world::World,
}

/// Читает и разбирает файл карты. Ошибка это готовое сообщение для
/// человека на английском, с именем файла.
pub fn load_map(path: &str) -> Result<Map, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) => return Err(format!("cannot read '{path}': {error}")),
    };
    match sim::map_text::parse_map(&text) {
        Ok(map) => Ok(map),
        Err(message) => Err(format!("{path}: {message}")),
    }
}

/// Места пяти пехотинцев в начале игры. Подобраны под карту `MAP_PATH`:
/// чуть ближе к камере, чем центр карты (64, 64), на ровной площадке.
/// Функция, а не константа: `Vec2Fixed::from_ints` нельзя вызвать
/// при объявлении `const`.
pub fn start_positions() -> [Vec2Fixed; 5] {
    [
        Vec2Fixed::from_ints(54, 59),
        Vec2Fixed::from_ints(59, 59),
        Vec2Fixed::from_ints(64, 59),
        Vec2Fixed::from_ints(59, 64),
        Vec2Fixed::from_ints(64, 64),
    ]
}

/// Места шести единиц техники в начале игры: два ряда по три восточнее
/// пехоты, на той же ровной площадке. Шаг 4 м: корпус длиной 2,6 м
/// разворачивается на месте, не задевая соседа.
pub fn vehicle_start_positions() -> [Vec2Fixed; 6] {
    [
        Vec2Fixed::from_ints(70, 60),
        Vec2Fixed::from_ints(74, 60),
        Vec2Fixed::from_ints(78, 60),
        Vec2Fixed::from_ints(70, 64),
        Vec2Fixed::from_ints(74, 64),
        Vec2Fixed::from_ints(78, 64),
    ]
}

/// Места десяти пехотинцев противника: шеренга напротив отряда игрока,
/// дальше от камеры. Шаг 3 м: сквозь такую шеренгу проехать нельзя
/// (`sim::enemy_hold`), а обогнуть её можно с любого края.
///
/// До ближайшего юнита игрока 48 м, дальше любого оружия: первый тик боя
/// не начинает. Его начнёт игрок или первая волна противника (`bot.rs`).
pub fn enemy_start_positions() -> [Vec2Fixed; 10] {
    [
        Vec2Fixed::from_ints(43, 112),
        Vec2Fixed::from_ints(46, 112),
        Vec2Fixed::from_ints(49, 112),
        Vec2Fixed::from_ints(52, 112),
        Vec2Fixed::from_ints(55, 112),
        Vec2Fixed::from_ints(58, 112),
        Vec2Fixed::from_ints(61, 112),
        Vec2Fixed::from_ints(64, 112),
        Vec2Fixed::from_ints(67, 112),
        Vec2Fixed::from_ints(70, 112),
    ]
}

/// Места четырёх машин противника: ряд за его пехотой.
pub fn enemy_vehicle_start_positions() -> [Vec2Fixed; 4] {
    [
        Vec2Fixed::from_ints(54, 117),
        Vec2Fixed::from_ints(58, 117),
        Vec2Fixed::from_ints(62, 117),
        Vec2Fixed::from_ints(66, 117),
    ]
}

/// Места двух гаубиц игрока: позади отряда, за длинной стеной. Ближе
/// нельзя: гаубица бьёт на 80 м и сама отъезжает к врагу ещё на 10 м,
/// а бой не должен начаться с первого тика. До шеренги противника отсюда
/// 88 м.
pub fn artillery_start_positions() -> [Vec2Fixed; 2] {
    [Vec2Fixed::from_ints(62, 24), Vec2Fixed::from_ints(68, 24)]
}

/// Мир в начале игры: карта, отряд игрока и отряд противника, все стоят
/// без приказов. В атаку противника потом шлёт `bot.rs`.
///
/// Пехота игрока создаётся первой и получает номера с 0 по 4, его
/// техника идёт за ней, потом противник: тесты приказов (`orders.rs`) берут
/// юниты по этим номерам и рассчитаны на пехоту. Гаубицы игрока последние,
/// чтобы прежние номера не сдвинулись.
///
/// `game_data` это параметры юнитов и оружия из файла (`data_file.rs`).
///
/// Места юнитов не зависят от карты. На чужой карте юнит может оказаться
/// в стене или за краем: правила «юнит внутри карты» в симуляции пока нет.
pub fn new_sim_world(map: Map, game_data: GameData) -> SimWorld {
    let mut world = sim::world::World::with_data(SEED, map, game_data);
    for position in start_positions() {
        world.create_unit(position, UnitKind::Infantry, PLAYER_SIDE);
    }
    for position in vehicle_start_positions() {
        world.create_unit(position, UnitKind::Vehicle, PLAYER_SIDE);
    }
    for position in enemy_start_positions() {
        world.create_unit(position, UnitKind::Infantry, ENEMY_SIDE);
    }
    for position in enemy_vehicle_start_positions() {
        world.create_unit(position, UnitKind::Vehicle, ENEMY_SIDE);
    }
    for position in artillery_start_positions() {
        world.create_unit(position, UnitKind::Artillery, PLAYER_SIDE);
    }
    SimWorld { world }
}

/// Следующая скорость: вдвое быстрее, но не больше `MAX_SPEED`.
pub fn faster(speed: f32) -> f32 {
    (speed * 2.0).min(MAX_SPEED)
}

/// Предыдущая скорость: вдвое медленнее, но не меньше `MIN_SPEED`.
pub fn slower(speed: f32) -> f32 {
    (speed / 2.0).max(MIN_SPEED)
}

/// Один шаг симуляции. Работает в расписании `FixedUpdate`: один запуск
/// это один тик, при любой скорости.
///
/// При прогоне сценария (`scenario_run.rs`) мир останавливается ровно
/// на последнем тике сценария. `run` это `Option`: в обычной игре
/// ресурса нет, и шаг делается всегда.
pub fn advance(
    mut sim_world: ResMut<SimWorld>,
    mut virtual_time: ResMut<Time<Virtual>>,
    run: Option<ResMut<ScenarioRun>>,
) {
    let mut run = match run {
        Some(run) => run,
        None => {
            sim_world.world.step();
            return;
        }
    };

    // Остановка последнего тика ещё не снята: это остаток запусков
    // `FixedUpdate` того же кадра или шаг, которого игрок не просил.
    if run.hold {
        return;
    }
    sim_world.world.step();
    if sim_world.world.tick.raw() == run.ticks {
        // Пауза остановит время со следующего кадра, флаг останавливает
        // мир уже сейчас.
        run.hold = true;
        virtual_time.pause();
    }
}

/// Управление временем с клавиатуры. Работает каждый кадр.
///
/// `just_pressed` верно только в том кадре, когда клавишу нажали:
/// удержание не даёт повторов.
pub fn controls(
    keys: Res<ButtonInput<KeyCode>>,
    mut virtual_time: ResMut<Time<Virtual>>,
    mut fixed_time: ResMut<Time<Fixed>>,
) {
    // Пауза: виртуальное время останавливается, и `FixedUpdate`
    // перестаёт запускаться. Скорость при этом сохраняется.
    if keys.just_pressed(KeyCode::Space) {
        if virtual_time.is_paused() {
            virtual_time.unpause();
        } else {
            virtual_time.pause();
        }
    }

    // Шаг на паузе. `Time<Fixed>` копит прошедшее время и запускает
    // `FixedUpdate` по разу на каждый накопленный тик. Кладём в копилку
    // ровно один тик: на следующем кадре `FixedUpdate` выполнится один
    // раз, тем же путём, что и обычные тики. Вне паузы клавиша ничего
    // не делает: время и так идёт.
    if keys.just_pressed(KeyCode::Period) && virtual_time.is_paused() {
        let one_tick = fixed_time.timestep();
        fixed_time.accumulate_overstep(one_tick);
    }

    // Скорость: виртуальное время идёт быстрее реального, поэтому
    // `FixedUpdate` запускается чаще. За один запуск по-прежнему один шаг.
    if keys.just_pressed(KeyCode::Equal) {
        let speed = faster(virtual_time.relative_speed());
        virtual_time.set_relative_speed(speed);
    }
    if keys.just_pressed(KeyCode::Minus) {
        let speed = slower(virtual_time.relative_speed());
        virtual_time.set_relative_speed(speed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::time::TimeUpdateStrategy;
    use sim::tick::Tick;
    use sim::unit::Unit;

    /// Ровная карта того же размера, что карта клиента.
    fn flat_map() -> Map {
        Map::new(32, 32)
    }

    // Сравнение `f32` через `==` здесь законно: все скорости это степени
    // двойки, они хранятся точно.

    #[test]
    fn faster_doubles_up_to_the_maximum() {
        assert_eq!(faster(1.0), 2.0);
        assert_eq!(faster(2.0), 4.0);
        assert_eq!(faster(4.0), 8.0);
        assert_eq!(faster(8.0), 8.0);
    }

    #[test]
    fn slower_halves_down_to_normal_speed() {
        assert_eq!(slower(8.0), 4.0);
        assert_eq!(slower(4.0), 2.0);
        assert_eq!(slower(2.0), 1.0);
        assert_eq!(slower(1.0), 1.0);
    }

    #[test]
    fn new_world_has_both_sides_standing_in_different_places() {
        let mut sim_world = new_sim_world(flat_map(), GameData::reference());
        assert_eq!(sim_world.world.tick, Tick::ZERO);
        assert_eq!(sim_world.world.commands.len(), 0);

        let units: Vec<Unit> = sim_world.world.units.iter().cloned().collect();
        assert_eq!(units.len(), 27);
        for (index, unit) in units.iter().enumerate() {
            assert_eq!(unit.destination(), None);
            // Игрок: пехота с номерами 0-4, техника 5-10. Потом противник:
            // пехота 11-20, техника 21-24. Последними гаубицы игрока.
            let (expected_kind, expected_side) = match index {
                0..=4 => (UnitKind::Infantry, PLAYER_SIDE),
                5..=10 => (UnitKind::Vehicle, PLAYER_SIDE),
                11..=20 => (UnitKind::Infantry, ENEMY_SIDE),
                21..=24 => (UnitKind::Vehicle, ENEMY_SIDE),
                _ => (UnitKind::Artillery, PLAYER_SIDE),
            };
            assert_eq!(unit.side, expected_side, "юнит {index}");
            assert_eq!(unit.kind, expected_kind, "юнит {index}");
            assert_eq!(unit.id.index as usize, index);
            for other in &units[index + 1..] {
                assert_ne!(unit.position, other.position);
                // Никто не начинает игру внутри соседа: между центрами
                // не меньше двух радиусов.
                let gap = (unit.position - other.position).length();
                assert!(gap >= unit.radius + other.radius, "юниты {index}");
            }
        }

        // Никто никуда не едет: после шага все на своих местах и без пути.
        sim_world.world.step();
        let after: Vec<Unit> = sim_world.world.units.iter().cloned().collect();
        assert_eq!(after.len(), units.len());
        for (unit, before) in after.iter().zip(&units) {
            assert_eq!(unit.position, before.position);
            assert_eq!(unit.destination(), None);
        }
    }

    #[test]
    fn sides_start_out_of_range_of_each_other() {
        // Параметры те же, что у игры: из файла.
        let text = include_str!("../../../data/game.txt");
        let game_data = data::parse::parse_game_data(text).expect("файл репозитория правильный");
        let sim_world = new_sim_world(flat_map(), game_data);
        let world = &sim_world.world;
        for unit in world.units.iter() {
            let range = sim::attack::weapon_range(world, unit.kind).expect("все вооружены");
            for other in world.units.iter() {
                if other.side != unit.side {
                    let distance = (other.position - unit.position).length();
                    assert!(distance > range, "{:?} и {:?}", unit.id, other.id);
                }
            }
        }
    }

    #[test]
    fn new_world_keeps_the_given_map() {
        let mut map = flat_map();
        map.set_passable(sim::map::CellCoord { x: 3, y: 4 }, false);
        let sim_world = new_sim_world(map.clone(), GameData::reference());
        assert_eq!(sim_world.world.map, map);
    }

    #[test]
    fn start_positions_are_passable_cells_of_the_client_map() {
        // Текст вставлен при сборке: тест не зависит от текущей папки.
        let text = include_str!("../../../maps/field_big.txt");
        let map = sim::map_text::parse_map(text).expect("файл карты из репозитория правильный");
        let mut positions = start_positions().to_vec();
        positions.extend(vehicle_start_positions());
        positions.extend(enemy_start_positions());
        positions.extend(enemy_vehicle_start_positions());
        positions.extend(artillery_start_positions());
        assert_eq!(positions.len(), 27);
        for position in positions {
            let cell = map.cell_at(position).expect("юнит стоит внутри карты");
            assert!(map.is_passable(cell), "{cell:?}");
        }
    }

    #[test]
    fn vehicles_start_on_level_ground() {
        // Корпус в начале игры не наклонён: земля ровная под ним
        // и на длину корпуса вокруг.
        let text = include_str!("../../../maps/field_big.txt");
        let map = sim::map_text::parse_map(text).expect("файл карты из репозитория правильный");
        let mut positions = vehicle_start_positions().to_vec();
        positions.extend(enemy_vehicle_start_positions());
        for position in positions {
            let centre = crate::unit_view::world_position(position);
            for (dx, dz) in [(0.0, 0.0), (2.6, 0.0), (-2.6, 0.0), (0.0, 2.6), (0.0, -2.6)] {
                let height =
                    crate::ground_height::ground_height(&map, centre.x + dx, centre.z + dz);
                assert_eq!(height, 0.0, "место {position:?}");
            }
        }
    }

    #[test]
    fn map_path_points_into_the_maps_folder() {
        // Тот же файл, что вставлен в тесты через `include_str!`.
        assert_eq!(MAP_PATH, "maps/field_big.txt");
    }

    #[test]
    fn load_map_reads_a_map_file() {
        // `cargo test` запускает тесты из папки крейта, поэтому путь
        // строится от неё.
        let path = format!("{}/../../{MAP_PATH}", env!("CARGO_MANIFEST_DIR"));
        let map = load_map(&path).expect("файл карты из репозитория правильный");
        assert_eq!(map.size_x(), 64);
        assert_eq!(map.size_y(), 64);
    }

    #[test]
    fn load_map_names_the_file_in_its_errors() {
        let missing = format!("{}/no_such_map.txt", env!("CARGO_MANIFEST_DIR"));
        let message = load_map(&missing).expect_err("файла нет");
        // Конец сообщения пишет операционная система: проверяем начало.
        assert!(
            message.starts_with(&format!("cannot read '{missing}': ")),
            "{message}"
        );

        // `Cargo.toml` это не карта: первая же запись ей незнакома.
        let not_a_map = format!("{}/Cargo.toml", env!("CARGO_MANIFEST_DIR"));
        let message = load_map(&not_a_map).expect_err("это не карта");
        assert!(
            message.starts_with(&format!("{not_a_map}: line ")),
            "{message}"
        );
    }

    /// Приложение Bevy без окна: только время, расписания и две системы
    /// этого модуля (шаг мира и управление временем). Каждый `app.update()` это один кадр, и время за кадр
    /// задано вручную: ровно один тик. Так тест не зависит от настоящих
    /// часов.
    fn test_app() -> App {
        let tick_time = Time::<Fixed>::from_hz(f64::from(sim::TICKS_PER_SECOND));
        let frame_time = TimeUpdateStrategy::ManualDuration(tick_time.timestep());

        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(tick_time)
            .insert_resource(frame_time)
            .insert_resource(new_sim_world(flat_map(), GameData::reference()))
            // Плагина ввода нет: клавиши тест нажимает сам.
            .init_resource::<ButtonInput<KeyCode>>()
            .add_systems(FixedUpdate, advance)
            .add_systems(Update, controls);
        app
    }

    /// Проживает один кадр и возвращает, на сколько тиков вырос мир.
    fn ticks_in_one_frame(app: &mut App) -> u32 {
        let before = app.world().resource::<SimWorld>().world.tick.raw();
        app.update();
        let after = app.world().resource::<SimWorld>().world.tick.raw();
        after - before
    }

    /// Кадр, в котором нажата клавиша. `controls` работает после
    /// `FixedUpdate`, поэтому нажатие сказывается со следующего кадра.
    fn frame_with_key(app: &mut App, key: KeyCode) -> u32 {
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(key);
        let ticks = ticks_in_one_frame(app);
        // Отпускаем и стираем «только что нажата»: в настоящем клиенте
        // это делает плагин ввода в начале каждого кадра.
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.release(key);
        keys.clear();
        ticks
    }

    #[test]
    fn one_frame_of_one_tick_length_is_one_step() {
        let mut app = test_app();
        // Первый кадр Bevy только запоминает начало отсчёта времени.
        app.update();
        assert_eq!(ticks_in_one_frame(&mut app), 1);
        assert_eq!(ticks_in_one_frame(&mut app), 1);
    }

    #[test]
    fn space_pauses_and_resumes() {
        let mut app = test_app();
        app.update();

        frame_with_key(&mut app, KeyCode::Space);
        assert_eq!(ticks_in_one_frame(&mut app), 0);
        assert_eq!(ticks_in_one_frame(&mut app), 0);

        frame_with_key(&mut app, KeyCode::Space);
        assert_eq!(ticks_in_one_frame(&mut app), 1);
    }

    #[test]
    fn period_on_pause_makes_exactly_one_step() {
        let mut app = test_app();
        app.update();
        frame_with_key(&mut app, KeyCode::Space);

        // Шаг виден на следующем кадре после нажатия, и только на нём.
        assert_eq!(frame_with_key(&mut app, KeyCode::Period), 0);
        assert_eq!(ticks_in_one_frame(&mut app), 1);
        assert_eq!(ticks_in_one_frame(&mut app), 0);

        // Два нажатия подряд это два шага.
        frame_with_key(&mut app, KeyCode::Period);
        assert_eq!(frame_with_key(&mut app, KeyCode::Period), 1);
        assert_eq!(ticks_in_one_frame(&mut app), 1);
        assert_eq!(ticks_in_one_frame(&mut app), 0);
    }

    #[test]
    fn period_without_pause_changes_nothing() {
        let mut app = test_app();
        app.update();
        frame_with_key(&mut app, KeyCode::Period);
        assert_eq!(ticks_in_one_frame(&mut app), 1);
    }

    #[test]
    fn equal_and_minus_change_steps_per_frame() {
        let mut app = test_app();
        app.update();

        frame_with_key(&mut app, KeyCode::Equal);
        assert_eq!(ticks_in_one_frame(&mut app), 2);
        frame_with_key(&mut app, KeyCode::Equal);
        assert_eq!(ticks_in_one_frame(&mut app), 4);

        frame_with_key(&mut app, KeyCode::Minus);
        assert_eq!(ticks_in_one_frame(&mut app), 2);
    }

    #[test]
    fn pause_keeps_the_speed() {
        let mut app = test_app();
        app.update();
        frame_with_key(&mut app, KeyCode::Equal);
        frame_with_key(&mut app, KeyCode::Equal);

        frame_with_key(&mut app, KeyCode::Space);
        assert_eq!(ticks_in_one_frame(&mut app), 0);
        frame_with_key(&mut app, KeyCode::Space);
        assert_eq!(ticks_in_one_frame(&mut app), 4);
    }
}
