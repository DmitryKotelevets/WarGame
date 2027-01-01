//! Приказы игрока выделенным юнитам, все правой кнопкой мыши:
//! - по земле: ехать в эту точку; протянуть и отпустить: ещё и встать
//!   лицом туда, куда протянул (`order_drag.rs`);
//! - по врагу: атаковать его (`Command::Attack`);
//! - по земле с зажатым Ctrl: идти туда с атакой (`Command::AttackMove`).
//!   Привычная для этого клавиша A занята: она двигает камеру.
//!
//! Атака уходит при нажатии кнопки. Приказ по земле здесь только
//! начинается, а уходит при отпускании (`order_drag::finish`): до него
//! неизвестно, клик это или протяжка.
//!
//! Клиент сам мир не меняет. Он ставит команду через
//! `World::schedule_command`, тем же путём, каким команды придут от ИИ
//! и из реплея. Применит её ближайший `step()`. Один выделенный юнит
//! получает `Command::MoveTo`, несколько получают одну
//! `Command::MoveGroup` на всех.
//!
//! Здесь единственное место, где `f32` клиента становится `Fixed`
//! симуляции (решение № 32 в docs/decisions.md). Точка клика посчитана
//! лучом в `f32`, а цель команды это `Fixed`. Детерминизм от этого
//! не страдает: в очередь команд и в реплей попадает уже готовый `Fixed`.
//!
//! Места юнитам группы вокруг точки клика клиент не считает: это
//! делает симуляция, когда применяет приказ (`sim::formation`). Поэтому
//! в очереди команд и в реплее лежит один приказ, а не его следствия.
//!
//! Клик мимо карты приказа не даёт. Луч у горизонта пересекает плоскость
//! высоты 0 за километры от сцены, и приказ туда увёл бы юниты навсегда.
//! Граница это прямоугольник карты (`terrain::GroundRect`). Клик
//! по непроходимой клетке внутри карты пока обычный приказ.

use bevy::prelude::*;
use sim::command::Command;
// У Bevy есть свой `Fixed`, поэтому число симуляции получает другое имя,
// как в `unit_view.rs`.
use sim::fixed::{FRACTION_BITS, Fixed as SimFixed};
use sim::unit::UnitId;
use sim::unit_store::UnitStore;
use sim::vec2::Vec2Fixed;

use crate::cursor::CursorGround;
use crate::inspector::PointerOverUi;
use crate::order_drag::{GroundDrag, OrderDrag};
use crate::order_marker::OrderMarker;
use crate::player::PLAYER_SIDE;
use crate::scenario_run::ScenarioRun;
use crate::selection::{Selection, unit_under_ray};
use crate::simulation::SimWorld;
use crate::terrain::GroundRect;
use crate::unit_view::{UnitView, world_position};

/// Число клиента как число симуляции. Обратная к `unit_view::fixed_to_f32`.
///
/// Считает через `f64`: он вмещает любое `f32` без потерь, и умножение
/// на 2^32 в нём точное. Остаток мельче одной доли `Fixed` округляется.
///
/// Не число (`NaN`) и бесконечность это паника: точки с такой
/// координатой под курсором быть не может, а тихий ноль отправил бы
/// юниты в центр карты.
pub fn f32_to_fixed(value: f32) -> SimFixed {
    assert!(
        value.is_finite(),
        "f32_to_fixed: the value is not a finite number: {value}"
    );
    // В `SimFixed` число хранится умноженным на 2^FRACTION_BITS.
    let scale = (1_u64 << FRACTION_BITS) as f64;
    let raw = (f64::from(value) * scale).round();
    SimFixed::from_raw(raw as i64)
}

/// Точка Bevy в точку симуляции: (x, высота, z) это (x, -z), решение
/// № 31. Высота отбрасывается: симуляция плоская.
pub fn sim_point(point: Vec3) -> Vec2Fixed {
    Vec2Fixed::new(f32_to_fixed(point.x), f32_to_fixed(-point.z))
}

/// Юниты из выделения, которым игрок вправе приказывать, в том же порядке.
///
/// Симуляция не проверяет, чей приказ пришёл, поэтому чужих отсеивает
/// клиент. В выделение чужой попадает кликом.
pub fn own_units(selected: &[UnitId], units: &UnitStore) -> Vec<UnitId> {
    let mut own = Vec::new();
    for id in selected {
        match units.get(*id) {
            Some(unit) => {
                if unit.side == PLAYER_SIDE {
                    own.push(*id);
                }
            }
            // Юнита уже нет: приказ ему симуляция всё равно пропустила бы.
            None => continue,
        }
    }
    own
}

/// Юниты, в которых можно попасть курсором, и где они нарисованы. Это же
/// имя типа избавляет подпись системы от длинной вложенной записи.
type DrawnUnits<'world, 'state> = Query<'world, 'state, (&'static UnitView, &'static Transform)>;

/// Враг под курсором. Из нескольких юнитов на луче считается ближний
/// к камере: если это свой, врага под курсором нет.
fn enemy_under_cursor(
    ray: Option<Ray3d>,
    drawn_units: &DrawnUnits,
    units: &UnitStore,
) -> Option<(UnitId, Vec3)> {
    let mut cubes: Vec<(UnitId, Vec3)> = Vec::new();
    for (view, transform) in drawn_units {
        cubes.push((view.id, transform.translation));
    }
    let id = unit_under_ray(ray?, &cubes)?;
    if units.get(id)?.side == PLAYER_SIDE {
        return None;
    }
    // Маркер ложится на землю под врагом, а не в точку за ним.
    Some((id, world_position(units.get(id)?.position)))
}

/// Нажатие правой кнопки: по врагу приказ атаковать, по земле начало
/// приказа ехать.
/// Работает каждый кадр после `cursor::track` и выделения мышью.
// У системы одиннадцать параметров, а clippy считает подозрительными функции
// длиннее семи. Параметры системы Bevy это список того, что она читает
// и пишет, поэтому проверка здесь выключена, как
// у `selection_drag::select_with_mouse`.
#[allow(clippy::too_many_arguments)]
pub fn give_orders(
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    drawn_units: DrawnUnits,
    cursor_ground: Res<CursorGround>,
    pointer_over_ui: Res<PointerOverUi>,
    ground: Res<GroundRect>,
    selection: Res<Selection>,
    mut sim_world: ResMut<SimWorld>,
    mut order_marker: ResMut<OrderMarker>,
    mut order_drag: ResMut<OrderDrag>,
    run: Option<ResMut<ScenarioRun>>,
) {
    if !buttons.just_pressed(MouseButton::Right) {
        return;
    }
    // Новое нажатие отменяет прежнее, даже если само ничего не начнёт.
    order_drag.active = None;
    if pointer_over_ui.over {
        // Кликнули по отладочному окну, а не по земле под ним.
        return;
    }
    let units = own_units(&selection.units, &sim_world.world.units);
    if units.is_empty() {
        // Приказывать некому. Маркер без приказа врал бы, что кто-то
        // поехал.
        return;
    }

    let enemy = enemy_under_cursor(cursor_ground.ray, &drawn_units, &sim_world.world.units);
    if let Some((target, point)) = enemy {
        let command = Command::Attack { units, target };
        send_order(
            &mut sim_world,
            run,
            &mut order_marker,
            vec![command],
            point,
            true,
        );
        return;
    }

    let (point, screen) = match (cursor_ground.point, cursor_ground.screen) {
        (Some(point), Some(screen)) => (point, screen),
        // Курсор не над землёй: ехать некуда.
        (None, _) | (_, None) => return,
    };
    if !crate::terrain::contains(&ground, point) {
        // Точка за краем карты.
        return;
    }
    order_drag.active = Some(GroundDrag {
        start: point,
        start_screen: screen,
        current: point,
        current_screen: screen,
        // Ctrl запоминается при нажатии: отпустить его чуть раньше кнопки
        // не должно превратить атаку в обычную поездку.
        with_attack: keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]),
    });
}

/// Отправляет приказ в симуляцию и ставит маркер в точку `point`.
/// Команд может быть несколько: они применятся на одном тике по порядку.
pub fn send_order(
    sim_world: &mut SimWorld,
    run: Option<ResMut<ScenarioRun>>,
    order_marker: &mut OrderMarker,
    commands: Vec<Command>,
    point: Vec3,
    is_attack: bool,
) {
    // Приказ на текущий тик: его применит ближайший `step()`. На паузе
    // команда ждёт в очереди, пока время не пойдёт.
    let tick = sim_world.world.tick;
    for command in commands {
        sim_world.world.schedule_command(tick, command);
    }

    // Прогон сценария с этого момента расходится с прогоном без окна:
    // хеш с эталоном больше не сойдётся (`scenario_run.rs`).
    if let Some(mut run) = run {
        run.modified = true;
    }

    // Отклик игроку сразу, в этом же кадре: маркер в точке приказа.
    // Симуляция применит команды только на ближайшем тике.
    order_marker.point = Some(point);
    order_marker.age = 0.0;
    order_marker.is_attack = is_attack;
}

/// Приказ ехать в точку на земле. Список юнитов не пуст.
pub fn ground_command(units: Vec<UnitId>, target: Vec2Fixed, with_attack: bool) -> Command {
    if with_attack {
        Command::AttackMove { units, target }
    } else if units.len() == 1 {
        // Один юнит едет ровно в точку клика.
        Command::MoveTo {
            unit: units[0],
            target,
        }
    } else {
        // Группа: один приказ на всех. Список попадает в очередь команд
        // и в хеш мира как есть, поэтому список выделения упорядочен
        // (`selection_drag::units_in_rect`).
        Command::MoveGroup { units, target }
    }
}

// Модуль тестов открыт для соседей: миром и приложением отсюда пользуются
// и тесты `order_drag`.
#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::unit_view::fixed_to_f32;
    use sim::unit::Unit;

    #[test]
    fn f32_becomes_the_same_number_in_fixed() {
        assert_eq!(f32_to_fixed(0.0), SimFixed::ZERO);
        assert_eq!(f32_to_fixed(1.0), SimFixed::ONE);
        assert_eq!(f32_to_fixed(-2.0), SimFixed::from_int(-2));
        assert_eq!(f32_to_fixed(0.25), SimFixed::from_ratio(1, 4));
        assert_eq!(f32_to_fixed(-2.5), SimFixed::from_ratio(-5, 2));
    }

    #[test]
    fn there_and_back_gives_the_same_f32() {
        // Числа, которые в двоичной записи не круглые. Все они по модулю
        // больше 1/512: у таких `f32` младший бит не мельче одной доли
        // `Fixed` (2^-32), и перевод туда и обратно ничего не теряет.
        for value in [0.1_f32, -0.3, 12.345, -24.999, 17.0 / 3.0] {
            assert_eq!(fixed_to_f32(f32_to_fixed(value)), value, "{value}");
        }
    }

    #[test]
    fn tiny_numbers_are_rounded_to_the_nearest_fixed_step() {
        // У 0.001 в `f32` есть биты мельче 2^-32: они округляются.
        // Ошибка не больше половины доли `Fixed`, то есть 2^-33 метра.
        let value = 0.001_f32;
        let back = fixed_to_f32(f32_to_fixed(value));
        let half_step = 0.5 / (1_u64 << FRACTION_BITS) as f32;
        assert!((back - value).abs() <= half_step, "{back}");

        // Число мельче половины доли становится нулём.
        assert_eq!(f32_to_fixed(1.0e-12), SimFixed::ZERO);
    }

    #[test]
    #[should_panic(expected = "not a finite number")]
    fn nan_is_a_panic() {
        f32_to_fixed(f32::NAN);
    }

    #[test]
    #[should_panic(expected = "not a finite number")]
    fn infinity_is_a_panic() {
        f32_to_fixed(f32::INFINITY);
    }

    #[test]
    fn bevy_z_is_minus_sim_y_and_height_is_dropped() {
        let expected = Vec2Fixed::from_ints(3, 4);
        assert_eq!(sim_point(Vec3::new(3.0, 0.0, -4.0)), expected);
        assert_eq!(sim_point(Vec3::new(3.0, 7.0, -4.0)), expected);
    }

    #[test]
    fn sim_point_is_the_reverse_of_world_position() {
        let point = Vec3::new(8.5, 0.0, -3.25);
        let back = world_position(sim_point(point));
        assert_eq!(back.x, point.x);
        assert_eq!(back.z, point.z);
    }

    /// Точка на земле, в которую тесты отдают приказ, и она же в осях
    /// симуляции. Дроби из степеней двойки: перевод точный.
    pub const CLICK: Vec3 = Vec3::new(8.5, 0.0, -3.25);

    pub fn click_target() -> Vec2Fixed {
        Vec2Fixed::new(SimFixed::from_ratio(17, 2), SimFixed::from_ratio(13, 4))
    }

    /// Ровная карта 32 на 32 клетки (64 на 64 м), как карта клиента.
    fn test_map() -> sim::map::Map {
        sim::map::Map::new(32, 32)
    }

    /// Мир этих тестов: ровная карта и пять стоящих пехотинцев. Свой,
    /// а не стартовый мир клиента (`simulation::new_sim_world`): тесты
    /// рассчитаны на эти места и расстояния, а стартовый мир меняется
    /// (шаг 6.5.5: карта больше, добавлена техника).
    fn test_world() -> SimWorld {
        let mut world = sim::world::World::new(2026, test_map());
        for (x, y) in [(22, 27), (27, 27), (32, 27), (27, 32), (32, 32)] {
            world.units.spawn(Vec2Fixed::from_ints(x, y));
        }
        SimWorld { world }
    }

    /// Приложение Bevy без окна: мир из пяти юнитов и системы приказа.
    /// Точку под курсором и выделение тест задаёт сам.
    pub fn test_app(point: Option<Vec3>, selected: Vec<UnitId>) -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<ButtonInput<KeyCode>>()
            .insert_resource(CursorGround {
                screen: Some(Vec2::ZERO),
                ray: None,
                point,
            })
            .insert_resource(Selection { units: selected })
            .insert_resource(test_world())
            .insert_resource(crate::terrain::ground_rect(&test_map()))
            .init_resource::<OrderMarker>()
            .init_resource::<PointerOverUi>()
            .init_resource::<OrderDrag>()
            .add_systems(Update, (give_orders, crate::order_drag::finish).chain());
        app
    }

    /// Идентификаторы всех пяти юнитов мира по порядку.
    pub fn unit_ids() -> Vec<UnitId> {
        let sim_world = test_world();
        sim_world.world.units.iter().map(|unit| unit.id).collect()
    }

    /// Клик: кадр, в котором кнопка нажата, и кадр, в котором отпущена.
    fn frame_with_button(app: &mut App, button: MouseButton) {
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(button);
        app.update();
        // Плагина ввода в тесте нет: отпускаем кнопку и стираем отметку
        // «только что нажата» сами.
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .reset_all();
        app.update();
    }

    fn step(app: &mut App) {
        app.world_mut().resource_mut::<SimWorld>().world.step();
    }

    fn units(app: &App) -> Vec<Unit> {
        let sim_world = app.world().resource::<SimWorld>();
        sim_world.world.units.iter().cloned().collect()
    }

    fn world_hash(app: &App) -> sim::hash::WorldHash {
        app.world().resource::<SimWorld>().world.hash()
    }

    /// Места, которые симуляция даст группе из двух юнитов вокруг точки
    /// клика: сама точка и соседнее место решётки.
    fn places_for_two() -> Vec<Vec2Fixed> {
        sim::formation::formation_points(&test_map(), click_target(), 2)
    }

    /// Команды, ждущие в очереди мира, по порядку.
    pub fn queued_commands(app: &App) -> Vec<Command> {
        let sim_world = app.world().resource::<SimWorld>();
        let mut commands = Vec::new();
        for scheduled in sim_world.world.commands.scheduled() {
            // `clone`: тест сравнивает копию команды, очередь остаётся
            // у мира.
            commands.push(scheduled.command.clone());
        }
        commands
    }

    /// Прогон сценария, в который игрок ещё не вмешивался.
    fn untouched_run() -> ScenarioRun {
        ScenarioRun {
            path: "scenarios/some.txt".to_string(),
            ticks: 100,
            hold: false,
            modified: false,
        }
    }

    #[test]
    fn order_marks_the_scenario_run_as_modified() {
        let ids = unit_ids();
        let mut app = test_app(Some(CLICK), vec![ids[1]]);
        app.insert_resource(untouched_run());

        // Кадр без клика прогон не трогает.
        app.update();
        assert!(!app.world().resource::<ScenarioRun>().modified);

        frame_with_button(&mut app, MouseButton::Right);
        assert!(app.world().resource::<ScenarioRun>().modified);
    }

    #[test]
    fn click_that_gives_no_order_leaves_the_scenario_run_untouched() {
        // Никто не выделен: приказа нет, мир прежний.
        let mut app = test_app(Some(CLICK), Vec::new());
        app.insert_resource(untouched_run());
        frame_with_button(&mut app, MouseButton::Right);
        assert!(!app.world().resource::<ScenarioRun>().modified);
    }

    #[test]
    fn right_click_orders_the_selected_units_and_only_them() {
        let ids = unit_ids();
        let mut app = test_app(Some(CLICK), vec![ids[1], ids[3]]);
        frame_with_button(&mut app, MouseButton::Right);
        // Команды применяет шаг мира.
        step(&mut app);

        let units = units(&app);
        // Двое получили два разных места вокруг точки клика.
        let places = places_for_two();
        let first = units[1].destination().expect("юнит 1 получил путь");
        let second = units[3].destination().expect("юнит 3 получил путь");
        assert_ne!(first, second);
        assert!(places.contains(&first));
        assert!(places.contains(&second));
        for index in [0, 2, 4] {
            assert_eq!(units[index].destination(), None);
        }
    }

    #[test]
    fn one_selected_unit_gets_a_plain_move_order() {
        let ids = unit_ids();
        let mut app = test_app(Some(CLICK), vec![ids[2]]);
        frame_with_button(&mut app, MouseButton::Right);

        assert_eq!(
            queued_commands(&app),
            vec![Command::MoveTo {
                unit: ids[2],
                target: click_target(),
            }]
        );
    }

    /// Куб юнита `id`, стоящий на месте.
    fn view_at(id: UnitId, at: Vec3) -> UnitView {
        UnitView {
            id,
            previous: at,
            current: at,
        }
    }

    /// Делает юнита `id` врагом, ставит его куб в `at` и направляет луч
    /// курсора на куб сверху.
    pub fn put_enemy_under_the_cursor(app: &mut App, id: UnitId, at: Vec3) {
        let mut sim_world = app.world_mut().resource_mut::<SimWorld>();
        let unit = sim_world.world.units.get_mut(id).expect("юнит есть");
        unit.side = crate::player::ENEMY_SIDE;
        app.world_mut()
            .spawn((view_at(id, at), Transform::from_translation(at)));
        let above = at + Vec3::Y * 50.0;
        app.world_mut().resource_mut::<CursorGround>().ray = Some(Ray3d::new(above, Dir3::NEG_Y));
    }

    #[test]
    fn right_click_on_an_enemy_orders_an_attack() {
        let ids = unit_ids();
        let mut app = test_app(Some(CLICK), vec![ids[1], ids[3]]);
        put_enemy_under_the_cursor(&mut app, ids[4], Vec3::new(8.0, 1.0, -3.0));
        frame_with_button(&mut app, MouseButton::Right);
        assert_eq!(
            queued_commands(&app),
            vec![Command::Attack {
                units: vec![ids[1], ids[3]],
                target: ids[4],
            }]
        );
        let marker = app.world().resource::<OrderMarker>();
        assert!(marker.is_attack);
        // Юнит 4 стоит в (32, 32): маркер там.
        assert_eq!(
            marker.point,
            Some(world_position(Vec2Fixed::from_ints(32, 32)))
        );
    }

    #[test]
    fn right_click_on_a_friend_in_front_of_an_enemy_is_a_plain_move() {
        let ids = unit_ids();
        let mut app = test_app(Some(CLICK), vec![ids[1]]);
        let at = Vec3::new(8.0, 1.0, -3.0);
        put_enemy_under_the_cursor(&mut app, ids[4], at);
        let friend = view_at(ids[2], at);
        let above = Transform::from_translation(at + Vec3::Y * 10.0);
        app.world_mut().spawn((friend, above));
        frame_with_button(&mut app, MouseButton::Right);
        assert_eq!(
            queued_commands(&app),
            vec![Command::MoveTo {
                unit: ids[1],
                target: click_target(),
            }]
        );
        assert!(!app.world().resource::<OrderMarker>().is_attack);
    }

    #[test]
    fn right_click_on_the_ground_with_ctrl_is_an_attack_move() {
        for key in [KeyCode::ControlLeft, KeyCode::ControlRight] {
            for selected in [vec![0], vec![1, 3]] {
                let ids = unit_ids();
                let units: Vec<UnitId> = selected.iter().map(|number| ids[*number]).collect();
                let mut app = test_app(Some(CLICK), units.clone());
                app.world_mut()
                    .resource_mut::<ButtonInput<KeyCode>>()
                    .press(key);
                frame_with_button(&mut app, MouseButton::Right);
                assert_eq!(
                    queued_commands(&app),
                    vec![Command::AttackMove {
                        units,
                        target: click_target(),
                    }]
                );
                assert!(app.world().resource::<OrderMarker>().is_attack);
            }
        }
    }

    #[test]
    fn several_selected_units_get_one_group_order() {
        let ids = unit_ids();
        let mut app = test_app(Some(CLICK), vec![ids[1], ids[3], ids[4]]);
        frame_with_button(&mut app, MouseButton::Right);

        // Один приказ на всех, список в порядке выделения.
        assert_eq!(
            queued_commands(&app),
            vec![Command::MoveGroup {
                units: vec![ids[1], ids[3], ids[4]],
                target: click_target(),
            }]
        );
    }

    #[test]
    fn ordered_units_arrive_at_their_places_around_the_clicked_point() {
        let ids = unit_ids();
        // Юниты 0 и 2: их дорога к точке клика не задевает остальных.
        // Юнит 4 по пути столкнул бы с места юнит 1.
        let mut app = test_app(Some(CLICK), vec![ids[0], ids[2]]);
        let before = units(&app);
        frame_with_button(&mut app, MouseButton::Right);

        // Самый дальний из двух едет около 34 м; при скорости 1/4 за тик
        // это меньше 150 шагов. С запасом.
        for _ in 0..200 {
            step(&mut app);
        }
        let after = units(&app);
        // Каждый приехал (путь пуст) и стоит ровно на одном из двух мест
        // группы, каждый на своём.
        let places = places_for_two();
        for index in [0, 2] {
            assert!(
                places.contains(&after[index].position),
                "юнит {index} стоит в {:?}",
                after[index].position
            );
            assert_eq!(after[index].destination(), None);
        }
        assert_ne!(after[0].position, after[2].position);
        // Остальные не сдвинулись.
        for index in [1, 3, 4] {
            assert_eq!(after[index], before[index]);
        }
    }

    #[test]
    fn selected_enemy_gets_no_order() {
        let ids = unit_ids();
        let mut app = test_app(Some(CLICK), vec![ids[1]]);
        let mut sim_world = app.world_mut().resource_mut::<SimWorld>();
        let unit = sim_world.world.units.get_mut(ids[1]).expect("юнит есть");
        unit.side = crate::player::ENEMY_SIDE;

        frame_with_button(&mut app, MouseButton::Right);
        assert!(queued_commands(&app).is_empty());
        // И маркера приказа нет.
        assert!(app.world().resource::<OrderMarker>().point.is_none());
    }

    #[test]
    fn right_click_without_a_selection_changes_nothing() {
        let mut app = test_app(Some(CLICK), vec![]);
        let before = world_hash(&app);
        frame_with_button(&mut app, MouseButton::Right);
        assert_eq!(world_hash(&app), before);
    }

    #[test]
    fn right_click_off_the_ground_changes_nothing() {
        let ids = unit_ids();

        // Курсор не над землёй.
        let mut app = test_app(None, ids.clone());
        let before = world_hash(&app);
        frame_with_button(&mut app, MouseButton::Right);
        assert_eq!(world_hash(&app), before);

        // Луч попал в плоскость далеко за краем карты.
        let far_away = Vec3::new(0.0, 0.0, -500.0);
        let mut app = test_app(Some(far_away), ids.clone());
        let before = world_hash(&app);
        frame_with_button(&mut app, MouseButton::Right);
        assert_eq!(world_hash(&app), before);

        // Сразу за каждым из четырёх краёв карты 64 на 64 м.
        for outside in [
            Vec3::new(-0.5, 0.0, -10.0),
            Vec3::new(64.5, 0.0, -10.0),
            Vec3::new(10.0, 0.0, 0.5),
            Vec3::new(10.0, 0.0, -64.5),
        ] {
            let mut app = test_app(Some(outside), ids.clone());
            let before = world_hash(&app);
            frame_with_button(&mut app, MouseButton::Right);
            assert_eq!(world_hash(&app), before, "{outside}");
        }
    }

    #[test]
    fn left_click_and_a_frame_without_clicks_change_nothing() {
        let mut app = test_app(Some(CLICK), unit_ids());
        let before = world_hash(&app);
        app.update();
        assert_eq!(world_hash(&app), before);
        frame_with_button(&mut app, MouseButton::Left);
        assert_eq!(world_hash(&app), before);
    }

    /// Маркер приказа: где он и сколько ему секунд.
    pub fn marker(app: &App) -> (Option<Vec3>, f32) {
        let order_marker = app.world().resource::<OrderMarker>();
        (order_marker.point, order_marker.age)
    }

    /// Ставит маркер, который уже успел постареть.
    fn put_old_marker(app: &mut App, point: Vec3) {
        let mut order_marker = app.world_mut().resource_mut::<OrderMarker>();
        order_marker.point = Some(point);
        order_marker.age = 0.3;
    }

    #[test]
    fn order_puts_a_fresh_marker_at_the_clicked_point() {
        let mut app = test_app(Some(CLICK), unit_ids());
        assert_eq!(marker(&app), (None, 0.0));
        frame_with_button(&mut app, MouseButton::Right);
        assert_eq!(marker(&app), (Some(CLICK), 0.0));
    }

    #[test]
    fn next_give_orderss_the_marker_and_makes_it_fresh_again() {
        let mut app = test_app(Some(CLICK), unit_ids());
        put_old_marker(&mut app, Vec3::new(-4.0, 0.0, 2.0));
        frame_with_button(&mut app, MouseButton::Right);
        assert_eq!(marker(&app), (Some(CLICK), 0.0));
    }

    #[test]
    fn without_an_order_the_marker_does_not_appear_or_change() {
        let old = Vec3::new(-4.0, 0.0, 2.0);
        let far_away = Vec3::new(0.0, 0.0, -500.0);
        // Правый клик без выделения, без точки, с точкой вне земли.
        let apps = [
            test_app(Some(CLICK), vec![]),
            test_app(None, unit_ids()),
            test_app(Some(far_away), unit_ids()),
        ];
        for mut app in apps {
            frame_with_button(&mut app, MouseButton::Right);
            assert_eq!(marker(&app), (None, 0.0));

            put_old_marker(&mut app, old);
            frame_with_button(&mut app, MouseButton::Right);
            assert_eq!(marker(&app), (Some(old), 0.3));
        }

        // Левый клик это не приказ.
        let mut app = test_app(Some(CLICK), unit_ids());
        put_old_marker(&mut app, old);
        frame_with_button(&mut app, MouseButton::Left);
        assert_eq!(marker(&app), (Some(old), 0.3));
    }

    #[test]
    fn right_click_over_a_debug_window_is_not_an_order() {
        let mut app = test_app(Some(CLICK), unit_ids());
        app.world_mut().resource_mut::<PointerOverUi>().over = true;
        let before = world_hash(&app);
        frame_with_button(&mut app, MouseButton::Right);
        assert_eq!(world_hash(&app), before);
        assert_eq!(marker(&app), (None, 0.0));
    }
}
