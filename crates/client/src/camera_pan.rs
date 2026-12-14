//! Панорама камеры клавишами и краем экрана.
//!
//! Панорама двигает фокус камеры (`CameraRig::focus`). Саму камеру
//! ставит `camera::place`.
//!
//! Направление панорамы это `Vec2` в «экранных» осях: x вправо, y вверх
//! по экрану. В мир оно переводится с учётом поворота камеры: W всегда
//! двигает вид вверх по экрану, куда бы камера ни смотрела. Без поворота
//! «вверх по экрану» это -Z в Bevy, то есть +y симуляции (решение № 31).
//!
//! Клавиши временные, до настраиваемых горячих клавиш (шаг 13.4):
//! WASD и стрелки.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use crate::camera::CameraRig;
use crate::terrain::GroundRect;

/// Скорость панорамы без зума, метров в секунду. С зумом умножается
/// на расстояние камеры: вдали вид проходит больше метров, а на экране
/// скорость остаётся той же.
const PAN_SPEED: f32 = 30.0;

/// Ширина полосы у края окна, в которой курсор двигает камеру.
/// В логических пикселях: на экранах высокой плотности полоса
/// остаётся той же видимой ширины.
const EDGE_MARGIN: f32 = 20.0;

/// Направление от клавиш. Противоположные клавиши гасят друг друга.
/// Длина не нормирована: W и D вместе дают (1, 1).
pub fn key_direction(keys: &ButtonInput<KeyCode>) -> Vec2 {
    let mut direction = Vec2::ZERO;
    if keys.pressed(KeyCode::KeyW) || keys.pressed(KeyCode::ArrowUp) {
        direction.y += 1.0;
    }
    if keys.pressed(KeyCode::KeyS) || keys.pressed(KeyCode::ArrowDown) {
        direction.y -= 1.0;
    }
    if keys.pressed(KeyCode::KeyD) || keys.pressed(KeyCode::ArrowRight) {
        direction.x += 1.0;
    }
    if keys.pressed(KeyCode::KeyA) || keys.pressed(KeyCode::ArrowLeft) {
        direction.x -= 1.0;
    }
    direction
}

/// Направление от курсора у края окна. `cursor` это положение курсора
/// в логических пикселях от левого верхнего угла окна; `None`, если
/// курсора в окне нет. В углу окна работают сразу два края.
pub fn edge_direction(cursor: Option<Vec2>, window_size: Vec2) -> Vec2 {
    let cursor = match cursor {
        Some(cursor) => cursor,
        None => return Vec2::ZERO,
    };

    let mut direction = Vec2::ZERO;
    if cursor.x < EDGE_MARGIN {
        direction.x -= 1.0;
    }
    if cursor.x > window_size.x - EDGE_MARGIN {
        direction.x += 1.0;
    }
    // Y курсора растёт вниз, а «вверх по экрану» это положительный y
    // направления, поэтому знаки обратные.
    if cursor.y < EDGE_MARGIN {
        direction.y += 1.0;
    }
    if cursor.y > window_size.y - EDGE_MARGIN {
        direction.y -= 1.0;
    }
    direction
}

/// Общее направление панорамы. Длина обрезана до 1: по диагонали
/// камера идёт с той же скоростью, а клавиша и край в одну сторону
/// не дают двойной скорости.
pub fn pan_direction(keys: Vec2, edge: Vec2) -> Vec2 {
    (keys + edge).clamp_length_max(1.0)
}

/// Фокус после панорамы в экранном направлении `direction` в течение
/// `seconds`. Фокус не выходит за прямоугольник карты `ground`.
pub fn moved_focus(rig: &CameraRig, ground: &GroundRect, direction: Vec2, seconds: f32) -> Vec3 {
    let distance = PAN_SPEED * rig.distance * seconds;
    // Без поворота «вверх по экрану» это -Z в Bevy. Тот же поворот,
    // что у камеры, переводит экранное направление в мир.
    let screen_step = Vec3::new(direction.x, 0.0, -direction.y) * distance;
    let moved = rig.focus + Quat::from_rotation_y(rig.yaw) * screen_step;

    // Карта занимает x от 0 до ширины и z от минус глубины до 0.
    Vec3::new(
        moved.x.clamp(0.0, ground.width),
        moved.y,
        moved.z.clamp(-ground.depth, 0.0),
    )
}

/// Панорама. Работает каждый кадр.
pub fn pan(
    keys: Res<ButtonInput<KeyCode>>,
    real_time: Res<Time<Real>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    ground: Res<GroundRect>,
    mut rigs: Query<&mut CameraRig>,
) {
    let edge = match windows.single() {
        // Окно не в фокусе: игрок в другой программе, и курсор у края
        // не должен увозить камеру.
        Ok(window) if window.focused => edge_direction(window.cursor_position(), window.size()),
        Ok(_) => Vec2::ZERO,
        // Главного окна нет: его уже закрыли, идёт последний кадр
        // перед выходом (или это тест без окна). Края нет, клавиши
        // работают как обычно.
        Err(_) => Vec2::ZERO,
    };
    let direction = pan_direction(key_direction(&keys), edge);

    let mut rig = rigs
        .single_mut()
        .expect("pan: there must be exactly one camera");
    let focus = moved_focus(&rig, &ground, direction, real_time.delta_secs());
    rig.focus = focus;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::{place, setup, start_rig};
    use bevy::time::TimeUpdateStrategy;
    use std::f32::consts::FRAC_PI_2;
    use std::time::Duration;

    // Сравнение `f32` через `==` в этих тестах законно там, где нет
    // поворота: числа 0, 1, 15, 40, 64, 0.125 и их произведения хранятся
    // точно, а поворот на угол 0 их не меняет.

    /// Карта тестов: 64 м по x и 40 м по y симуляции. Стороны разные,
    /// чтобы перепутанные оси были видны.
    const GROUND: GroundRect = GroundRect {
        width: 64.0,
        depth: 40.0,
    };

    fn keys_with(pressed: &[KeyCode]) -> ButtonInput<KeyCode> {
        let mut keys = ButtonInput::<KeyCode>::default();
        for key in pressed {
            keys.press(*key);
        }
        keys
    }

    #[test]
    fn keys_give_a_direction() {
        assert_eq!(key_direction(&keys_with(&[])), Vec2::ZERO);
        assert_eq!(key_direction(&keys_with(&[KeyCode::KeyW])), Vec2::Y);
        assert_eq!(key_direction(&keys_with(&[KeyCode::ArrowUp])), Vec2::Y);
        assert_eq!(key_direction(&keys_with(&[KeyCode::KeyS])), -Vec2::Y);
        assert_eq!(key_direction(&keys_with(&[KeyCode::KeyA])), -Vec2::X);
        assert_eq!(key_direction(&keys_with(&[KeyCode::ArrowRight])), Vec2::X);
    }

    #[test]
    fn opposite_keys_cancel_and_neighbours_add() {
        let both = keys_with(&[KeyCode::KeyW, KeyCode::KeyS]);
        assert_eq!(key_direction(&both), Vec2::ZERO);

        let diagonal = keys_with(&[KeyCode::KeyW, KeyCode::KeyD]);
        assert_eq!(key_direction(&diagonal), Vec2::new(1.0, 1.0));

        // Две клавиши одного направления не дают двойку.
        let same = keys_with(&[KeyCode::KeyW, KeyCode::ArrowUp]);
        assert_eq!(key_direction(&same), Vec2::Y);
    }

    #[test]
    fn cursor_near_an_edge_gives_a_direction_to_that_edge() {
        let size = Vec2::new(800.0, 600.0);
        let at = |x: f32, y: f32| edge_direction(Some(Vec2::new(x, y)), size);

        assert_eq!(at(400.0, 300.0), Vec2::ZERO);
        assert_eq!(at(2.0, 300.0), Vec2::new(-1.0, 0.0));
        assert_eq!(at(798.0, 300.0), Vec2::new(1.0, 0.0));
        // Верх окна это маленький Y курсора.
        assert_eq!(at(400.0, 2.0), Vec2::new(0.0, 1.0));
        assert_eq!(at(400.0, 598.0), Vec2::new(0.0, -1.0));
        assert_eq!(at(2.0, 2.0), Vec2::new(-1.0, 1.0));
        // Сразу за полосой край не работает.
        assert_eq!(at(EDGE_MARGIN + 1.0, 300.0), Vec2::ZERO);
    }

    #[test]
    fn no_cursor_in_the_window_means_no_edge() {
        assert_eq!(edge_direction(None, Vec2::new(800.0, 600.0)), Vec2::ZERO);
    }

    #[test]
    fn pan_direction_is_never_longer_than_one() {
        let diagonal = pan_direction(Vec2::new(1.0, 1.0), Vec2::ZERO);
        // Корень из двух в `f32` не точен, поэтому сравнение с допуском.
        assert!((diagonal.length() - 1.0).abs() < 1e-6);

        // Клавиша и край в одну сторону.
        assert_eq!(pan_direction(Vec2::X, Vec2::X), Vec2::X);
        // В разные стороны: гасят друг друга.
        assert_eq!(pan_direction(Vec2::X, -Vec2::X), Vec2::ZERO);
        // Одна клавиша проходит без изменений.
        assert_eq!(pan_direction(Vec2::Y, Vec2::ZERO), Vec2::Y);
    }

    /// Камера без зума и поворота с фокусом в этой точке.
    fn rig_at(focus: Vec3) -> CameraRig {
        CameraRig {
            focus,
            ..start_rig()
        }
    }

    #[test]
    fn focus_moves_with_pan_speed() {
        let start = rig_at(Vec3::ZERO);
        // Полсекунды: 15 м, внутри карты.
        let right = moved_focus(&start, &GROUND, Vec2::X, 0.5);
        assert_eq!(right, Vec3::new(PAN_SPEED * 0.5, 0.0, 0.0));

        // «Вверх по экрану» уменьшает Z.
        let up = moved_focus(&start, &GROUND, Vec2::Y, 0.5);
        assert_eq!(up, Vec3::new(0.0, 0.0, -PAN_SPEED * 0.5));

        assert_eq!(moved_focus(&rig_at(right), &GROUND, Vec2::ZERO, 0.5), right);
    }

    #[test]
    fn focus_stops_at_the_edge_of_the_map() {
        // Из середины карты. За 10 секунд фокус ушёл бы на 300 м.
        let start = rig_at(Vec3::new(30.0, 0.0, -20.0));
        assert_eq!(moved_focus(&start, &GROUND, Vec2::X, 10.0).x, 64.0);
        assert_eq!(moved_focus(&start, &GROUND, -Vec2::X, 10.0).x, 0.0);
        // «Вверх по экрану» это дальний край карты: z равен минус глубине.
        assert_eq!(moved_focus(&start, &GROUND, Vec2::Y, 10.0).z, -40.0);
        assert_eq!(moved_focus(&start, &GROUND, -Vec2::Y, 10.0).z, 0.0);
    }

    #[test]
    fn after_a_turn_up_the_screen_is_a_different_world_direction() {
        // Четверть оборота: камера стоит на +X и смотрит в сторону -X.
        // Фокус в середине карты, чтобы 15 м влево остались внутри неё.
        let start = Vec3::new(30.0, 0.0, -20.0);
        let turned = CameraRig {
            focus: start,
            yaw: FRAC_PI_2,
            ..start_rig()
        };
        let up = moved_focus(&turned, &GROUND, Vec2::Y, 0.5);
        let expected = start + Vec3::new(-PAN_SPEED * 0.5, 0.0, 0.0);
        // Синус и косинус в `f32` не точны: сравнение с допуском.
        assert!((up - expected).length() < 1e-4, "{up}");
    }

    #[test]
    fn far_camera_pans_proportionally_faster() {
        let far = CameraRig {
            distance: 1.5,
            ..start_rig()
        };
        let right = moved_focus(&far, &GROUND, Vec2::X, 0.5);
        assert_eq!(right, Vec3::new(PAN_SPEED * 1.5 * 0.5, 0.0, 0.0));
    }

    /// Кадр длится 1/8 секунды: это число и сдвиг за кадр (3,75 м)
    /// хранятся в `f32` точно.
    const FRAME: Duration = Duration::from_millis(125);

    /// Приложение Bevy без окна: время, камера, панорама и расстановка.
    /// Время за кадр задано вручную, тест не зависит от настоящих часов.
    fn test_app() -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME))
            .insert_resource(GROUND)
            // Плагина ввода нет: клавиши тест нажимает сам.
            .init_resource::<ButtonInput<KeyCode>>()
            .add_systems(Startup, setup)
            .add_systems(Update, (pan, place).chain());
        // Первый кадр: создаётся камера, Bevy запоминает начало отсчёта.
        app.update();
        app
    }

    /// Фокус, положение и поворот камеры.
    fn camera(app: &mut App) -> (Vec3, Vec3, Quat) {
        let mut query = app.world_mut().query::<(&CameraRig, &Transform)>();
        let (rig, transform) = query.single(app.world()).expect("камера одна");
        (rig.focus, transform.translation, transform.rotation)
    }

    fn press(app: &mut App, key: KeyCode) {
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(key);
    }

    fn run_frames(app: &mut App, count: u32) {
        for _ in 0..count {
            app.update();
        }
    }

    /// Четыре кадра по 1/8 секунды это полсекунды, 15 м.
    const HALF_SECOND_PATH: f32 = PAN_SPEED * 0.5;

    #[test]
    fn held_key_moves_the_focus_and_the_camera_together() {
        let mut app = test_app();
        let (focus_before, position_before, rotation_before) = camera(&mut app);
        assert_eq!(focus_before, Vec3::ZERO);

        press(&mut app, KeyCode::KeyD);
        run_frames(&mut app, 4);

        let (focus, position, rotation) = camera(&mut app);
        assert_eq!(focus, Vec3::new(HALF_SECOND_PATH, 0.0, 0.0));
        assert_eq!(
            position - position_before,
            Vec3::new(HALF_SECOND_PATH, 0.0, 0.0)
        );
        assert_eq!(rotation, rotation_before);
    }

    #[test]
    fn without_keys_the_camera_stands_still() {
        let mut app = test_app();
        let before = camera(&mut app);
        run_frames(&mut app, 4);
        assert_eq!(camera(&mut app), before);
    }

    #[test]
    fn camera_moves_while_the_simulation_is_paused() {
        let mut app = test_app();
        app.world_mut().resource_mut::<Time<Virtual>>().pause();

        press(&mut app, KeyCode::KeyD);
        run_frames(&mut app, 4);

        let (focus, _, _) = camera(&mut app);
        assert_eq!(focus.x, HALF_SECOND_PATH);
    }

    #[test]
    fn simulation_speed_does_not_change_camera_speed() {
        let mut app = test_app();
        app.world_mut()
            .resource_mut::<Time<Virtual>>()
            .set_relative_speed(8.0);

        press(&mut app, KeyCode::KeyD);
        run_frames(&mut app, 4);

        let (focus, _, _) = camera(&mut app);
        assert_eq!(focus.x, HALF_SECOND_PATH);
    }

    /// Ставит в приложение главное окно с курсором у правого края.
    /// `Window` это обычный компонент: настоящее окно системы
    /// создаёт отдельный плагин, которого в тесте нет.
    fn add_window_with_cursor_at_the_right_edge(app: &mut App, focused: bool) {
        let mut window = Window {
            focused,
            ..default()
        };
        let size = window.size();
        window.set_cursor_position(Some(Vec2::new(size.x - 2.0, size.y / 2.0)));
        app.world_mut().spawn((window, PrimaryWindow));
    }

    #[test]
    fn cursor_at_the_edge_of_a_focused_window_moves_the_camera() {
        let mut app = test_app();
        add_window_with_cursor_at_the_right_edge(&mut app, true);
        run_frames(&mut app, 4);

        let (focus, _, _) = camera(&mut app);
        assert_eq!(focus.x, HALF_SECOND_PATH);
    }

    #[test]
    fn cursor_at_the_edge_of_an_unfocused_window_does_nothing() {
        let mut app = test_app();
        add_window_with_cursor_at_the_right_edge(&mut app, false);
        run_frames(&mut app, 4);

        let (focus, _, _) = camera(&mut app);
        assert_eq!(focus, Vec3::ZERO);
    }
}
