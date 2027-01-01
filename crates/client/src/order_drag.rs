//! Приказ по земле, пока зажата правая кнопка: клик или протяжка.
//!
//! Нажатие запоминает `orders::give_orders`, здесь всё остальное. Кнопку
//! отпустили почти там же: это клик, юниты едут в точку нажатия. Протянули
//! дальше порога: они едут туда же и встают лицом вдоль протяжки. Для
//! симуляции это две команды одного тика, приказ ехать и за ним
//! `Command::Face` (почему в таком порядке, сказано в `sim::facing`).
//!
//! Пока кнопка зажата, приказа ещё нет, но кольцо в точке нажатия видно
//! сразу: без отклика управление ощущалось бы вязким.
//!
//! Порог считается в пикселях экрана, а не в метрах: пока кнопка зажата,
//! камера может ехать, и точка на земле под неподвижным курсором уходит.
//! Клик на ходу камеры должен остаться кликом.
//!
//! Система смотрит на «кнопка не зажата», а не на событие отпускания,
//! как рамка выделения (`selection_drag.rs`): потерянное событие
//! не оставит стрелку висеть.

use bevy::prelude::*;
use sim::command::Command;
use sim::vec2::Vec2Fixed;

use crate::combat_debug::arrow_head;
use crate::cursor::CursorGround;
use crate::debug_draw::path_line;
use crate::ground_height::ring_on_ground;
use crate::order_marker::{OrderMarker, START_RADIUS, order_color};
use crate::orders::{ground_command, own_units, send_order, sim_point};
use crate::scenario_run::ScenarioRun;
use crate::selection::Selection;
use crate::simulation::SimWorld;

/// Сдвиг курсора в логических пикселях, после которого нажатие считается
/// протяжкой. Больше, чем у рамки выделения: отряд, который от дрогнувшей
/// руки встал боком, заметнее случайной рамки.
const DRAG_THRESHOLD_PX: f32 = 12.0;

/// Начатый приказ по земле. Точки земли в координатах Bevy, места курсора
/// в логических пикселях окна.
pub struct GroundDrag {
    /// Куда нажали: сюда поедут юниты.
    pub start: Vec3,
    pub start_screen: Vec2,
    /// Где курсор сейчас. Если он ушёл с земли или из окна, здесь остаётся
    /// последнее известное место.
    pub current: Vec3,
    pub current_screen: Vec2,
    /// При нажатии был зажат Ctrl: ехать с атакой.
    pub with_attack: bool,
}

/// Приказ, который игрок сейчас отдаёт. `None`: кнопка не зажата или
/// нажатие было не по земле.
#[derive(Resource, Default)]
pub struct OrderDrag {
    pub active: Option<GroundDrag>,
}

/// Протяжка это или клик: сдвинулся ли курсор дальше порога.
fn is_drag(drag: &GroundDrag) -> bool {
    drag.start_screen.distance(drag.current_screen) > DRAG_THRESHOLD_PX
}

/// Курс, который задаёт протяжка, в осях симуляции. Длина любая: к единице
/// его приводит симуляция. `None`: это клик, курса нет.
fn drag_direction(drag: &GroundDrag) -> Option<Vec2Fixed> {
    if !is_drag(drag) {
        return None;
    }
    Some(sim_point(drag.current) - sim_point(drag.start))
}

/// Следит за зажатой правой кнопкой и отправляет приказ, когда её
/// отпустили. Работает каждый кадр после `orders::give_orders`.
pub fn finish(
    buttons: Res<ButtonInput<MouseButton>>,
    cursor_ground: Res<CursorGround>,
    selection: Res<Selection>,
    mut order_drag: ResMut<OrderDrag>,
    mut sim_world: ResMut<SimWorld>,
    mut order_marker: ResMut<OrderMarker>,
    run: Option<ResMut<ScenarioRun>>,
) {
    let drag = match &mut order_drag.active {
        Some(drag) => drag,
        None => return,
    };
    // Точка и место на экране меняются только вместе, иначе они были бы
    // из разных кадров.
    if let (Some(point), Some(screen)) = (cursor_ground.point, cursor_ground.screen) {
        drag.current = point;
        drag.current_screen = screen;
    }
    if buttons.pressed(MouseButton::Right) {
        return;
    }

    // Кнопку отпустили.
    let start = drag.start;
    let with_attack = drag.with_attack;
    let direction = drag_direction(drag);
    order_drag.active = None;

    let units = own_units(&selection.units, &sim_world.world.units);
    if units.is_empty() {
        // Пока кнопка была зажата, все выделенные погибли.
        return;
    }
    // `clone`: список нужен обеим командам, а каждая хранит свой.
    let mut commands = vec![ground_command(units.clone(), sim_point(start), with_attack)];
    if let Some(direction) = direction {
        commands.push(Command::Face { units, direction });
    }
    send_order(
        &mut sim_world,
        run,
        &mut order_marker,
        commands,
        start,
        with_attack,
    );
}

/// Рисует начатый приказ: кольцо в точке нажатия, а при протяжке ещё
/// и стрелку к курсору. Работает каждый кадр после `finish`.
pub fn draw(order_drag: Res<OrderDrag>, sim_world: Res<SimWorld>, mut gizmos: Gizmos) {
    let drag = match &order_drag.active {
        Some(drag) => drag,
        None => return,
    };
    let map = &sim_world.world.map;
    let color = order_color(drag.with_attack);
    gizmos.linestrip(ring_on_ground(map, drag.start, START_RADIUS), color);

    if !is_drag(drag) {
        return;
    }
    let shaft = path_line(map, sim_point(drag.start), &[sim_point(drag.current)]);
    gizmos.linestrip(shaft, color);
    // Плоские координаты Bevy: x и z.
    let from = Vec2::new(drag.start.x, drag.start.z);
    let tip = Vec2::new(drag.current.x, drag.current.z);
    // Точки могут совпасть, если камера ехала: тогда остриё сжимается
    // в точку.
    let direction = (tip - from).normalize_or_zero();
    gizmos.linestrip(arrow_head(map, tip, direction), color);
}

// Модуль тестов открыт для соседей: начатый приказ нужен тестам `menu`
// и `restart`.
#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::inspector::PointerOverUi;
    use crate::orders::tests::{
        CLICK, click_target, marker, put_enemy_under_the_cursor, queued_commands, test_app,
        unit_ids,
    };
    use sim::unit::UnitId;

    /// Какой-нибудь начатый приказ.
    pub fn some_drag() -> GroundDrag {
        GroundDrag {
            start: CLICK,
            start_screen: Vec2::ZERO,
            current: CLICK,
            current_screen: Vec2::ZERO,
            with_attack: false,
        }
    }

    fn set_button(app: &mut App, pressed: bool) {
        let mut buttons = app.world_mut().resource_mut::<ButtonInput<MouseButton>>();
        // Плагина ввода в тесте нет: отметку «только что» стираем сами.
        buttons.clear();
        if pressed {
            buttons.press(MouseButton::Right);
        } else {
            buttons.release(MouseButton::Right);
        }
        app.update();
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .clear();
    }

    /// Кадр, в котором курсор оказался в новом месте.
    fn move_cursor(app: &mut App, point: Option<Vec3>, screen: Option<Vec2>) {
        let mut cursor_ground = app.world_mut().resource_mut::<CursorGround>();
        cursor_ground.point = point;
        cursor_ground.screen = screen;
        app.update();
    }

    fn is_active(app: &App) -> bool {
        app.world().resource::<OrderDrag>().active.is_some()
    }

    fn move_to(unit: UnitId) -> Command {
        Command::MoveTo {
            unit,
            target: click_target(),
        }
    }

    /// Конец протяжки: на 4 м вправо и на 2 м дальше от камеры. В осях
    /// симуляции это (4, 2).
    const DRAGGED: Vec3 = Vec3::new(12.5, 0.0, -5.25);
    const FAR_ON_SCREEN: Vec2 = Vec2::new(60.0, 30.0);

    #[test]
    fn order_waits_for_the_release() {
        let ids = unit_ids();
        let mut app = test_app(Some(CLICK), vec![ids[1]]);
        set_button(&mut app, true);
        move_cursor(&mut app, Some(DRAGGED), Some(FAR_ON_SCREEN));
        assert!(is_active(&app));
        assert!(queued_commands(&app).is_empty());
        assert_eq!(marker(&app).0, None);

        set_button(&mut app, false);
        assert!(!is_active(&app));
        // Маркер там, куда едут, а не там, где отпустили.
        assert_eq!(marker(&app), (Some(CLICK), 0.0));

        // Следующие кадры приказ не повторяют.
        app.update();
        assert_eq!(queued_commands(&app).len(), 2);
    }

    #[test]
    fn drag_orders_to_go_and_then_to_face() {
        let ids = unit_ids();
        let group = vec![ids[1], ids[3]];
        let target = click_target();
        let cases = [
            (vec![ids[1]], false, move_to(ids[1])),
            (
                group.clone(),
                false,
                Command::MoveGroup {
                    units: group.clone(),
                    target,
                },
            ),
            (
                group.clone(),
                true,
                Command::AttackMove {
                    units: group,
                    target,
                },
            ),
        ];
        for (units, ctrl, expected) in cases {
            let mut app = test_app(Some(CLICK), units.clone());
            if ctrl {
                app.world_mut()
                    .resource_mut::<ButtonInput<KeyCode>>()
                    .press(KeyCode::ControlLeft);
            }
            set_button(&mut app, true);
            // Ctrl отпущен раньше кнопки: приказ всё равно с атакой.
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .reset_all();
            move_cursor(&mut app, Some(DRAGGED), Some(FAR_ON_SCREEN));
            set_button(&mut app, false);

            let face = Command::Face {
                units,
                direction: Vec2Fixed::from_ints(4, 2),
            };
            assert_eq!(queued_commands(&app), vec![expected, face]);
            assert_eq!(app.world().resource::<OrderMarker>().is_attack, ctrl);
        }
    }

    #[test]
    fn dragged_unit_arrives_and_faces_that_way() {
        let ids = unit_ids();
        let mut app = test_app(Some(CLICK), vec![ids[0]]);
        set_button(&mut app, true);
        move_cursor(&mut app, Some(DRAGGED), Some(FAR_ON_SCREEN));
        set_button(&mut app, false);

        let world = &mut app.world_mut().resource_mut::<SimWorld>().world;
        for _ in 0..200 {
            world.step();
        }
        let unit = world.units.get(ids[0]).expect("юнит жив");
        assert_eq!(unit.position, click_target());
        let expected = Vec2Fixed::from_ints(4, 2).normalize();
        assert_eq!(unit.facing, expected);
        assert_eq!(Some(unit.heading), expected);
    }

    #[test]
    fn small_shift_or_a_moving_camera_is_still_a_click() {
        let ids = unit_ids();
        // Рука дрогнула; камера уехала, а курсор на месте; курсор ушёл
        // и вернулся.
        let paths = [
            vec![Vec2::new(12.0, 0.0)],
            vec![Vec2::ZERO],
            vec![FAR_ON_SCREEN, Vec2::ZERO],
        ];
        for path in paths {
            let mut app = test_app(Some(CLICK), vec![ids[1]]);
            set_button(&mut app, true);
            for screen in path {
                move_cursor(&mut app, Some(DRAGGED), Some(screen));
            }
            set_button(&mut app, false);
            assert_eq!(queued_commands(&app), vec![move_to(ids[1])]);
        }
    }

    #[test]
    fn cursor_off_the_ground_leaves_the_last_known_direction() {
        let ids = unit_ids();
        let mut app = test_app(Some(CLICK), vec![ids[1]]);
        set_button(&mut app, true);
        move_cursor(&mut app, Some(DRAGGED), Some(FAR_ON_SCREEN));
        // Над небом, потом вне окна.
        move_cursor(&mut app, None, Some(Vec2::new(90.0, 90.0)));
        move_cursor(&mut app, None, None);
        set_button(&mut app, false);
        assert_eq!(
            queued_commands(&app)[1],
            Command::Face {
                units: vec![ids[1]],
                direction: Vec2Fixed::from_ints(4, 2),
            }
        );
    }

    #[test]
    fn press_on_an_enemy_attacks_at_once_and_starts_no_drag() {
        let ids = unit_ids();
        let mut app = test_app(Some(CLICK), vec![ids[1]]);
        put_enemy_under_the_cursor(&mut app, ids[4], Vec3::new(8.0, 1.0, -3.0));
        set_button(&mut app, true);
        assert!(!is_active(&app));
        let attack = Command::Attack {
            units: vec![ids[1]],
            target: ids[4],
        };
        assert_eq!(queued_commands(&app), vec![attack.clone()]);

        move_cursor(&mut app, Some(DRAGGED), Some(FAR_ON_SCREEN));
        set_button(&mut app, false);
        assert_eq!(queued_commands(&app), vec![attack]);
    }

    #[test]
    fn press_that_cannot_be_an_order_starts_no_drag() {
        let off_the_map = Vec3::new(0.0, 0.0, -500.0);
        let mut over_a_window = test_app(Some(CLICK), unit_ids());
        over_a_window
            .world_mut()
            .resource_mut::<PointerOverUi>()
            .over = true;
        let apps = [
            test_app(Some(CLICK), vec![]),
            test_app(None, unit_ids()),
            test_app(Some(off_the_map), unit_ids()),
            over_a_window,
        ];
        for mut app in apps {
            // Осталось от нажатия, конец которого потерялся.
            app.world_mut().resource_mut::<OrderDrag>().active = Some(some_drag());
            set_button(&mut app, true);
            assert!(!is_active(&app));
            set_button(&mut app, false);
            assert!(queued_commands(&app).is_empty());
        }
    }

    #[test]
    fn drag_may_end_over_a_debug_window_or_off_the_map() {
        let ids = unit_ids();
        let mut app = test_app(Some(CLICK), vec![ids[1]]);
        set_button(&mut app, true);
        app.world_mut().resource_mut::<PointerOverUi>().over = true;
        let off_the_map = Vec3::new(-20.0, 0.0, CLICK.z);
        move_cursor(&mut app, Some(off_the_map), Some(FAR_ON_SCREEN));
        set_button(&mut app, false);
        assert_eq!(queued_commands(&app).len(), 2);
    }

    #[test]
    fn no_order_if_every_selected_unit_died_during_the_drag() {
        let mut app = test_app(Some(CLICK), unit_ids());
        set_button(&mut app, true);
        app.world_mut().resource_mut::<Selection>().units.clear();
        set_button(&mut app, false);
        assert!(!is_active(&app));
        assert!(queued_commands(&app).is_empty());
        assert_eq!(marker(&app).0, None);
    }

    #[test]
    fn cancelled_drag_gives_no_order_on_release() {
        let mut app = test_app(Some(CLICK), unit_ids());
        set_button(&mut app, true);
        // Так её снимают меню и рестарт.
        app.world_mut().resource_mut::<OrderDrag>().active = None;
        move_cursor(&mut app, Some(DRAGGED), Some(FAR_ON_SCREEN));
        set_button(&mut app, false);
        assert!(queued_commands(&app).is_empty());
    }
}
