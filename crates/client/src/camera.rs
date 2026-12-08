//! Камера: создание и панорама клавишами и краем экрана.
//!
//! Камера описывается фокусом: точкой на земле, на которую она смотрит.
//! Панорама двигает фокус, а камера каждый кадр ставится относительно
//! него на постоянное смещение. Двигать саму камеру было бы короче,
//! но зум и поворот (шаг 3.2) идут вокруг точки на земле, и границы
//! карты естественно задавать для неё же, а не для точки в воздухе.
//!
//! Камера живёт по реальному времени (`Time<Real>`): она работает
//! на паузе симуляции и не ускоряется вместе с ней.
//!
//! Направление панорамы это `Vec2` в «экранных» осях: x вправо, y вверх
//! по экрану. Пока камера не поворачивается, «вверх по экрану» это -Z
//! в Bevy, то есть +y симуляции (решение № 31).
//!
//! Клавиши временные, до настраиваемых горячих клавиш (шаг 13.4):
//! WASD и стрелки.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use crate::scene::GROUND_SIZE;

/// Камера стоит на этой высоте над фокусом (метры)...
const CAMERA_HEIGHT: f32 = 40.0;

/// ...и отодвинута от него на это расстояние по Z (метры).
/// 40 вверх и 28 назад дают угол примерно 55 градусов к земле,
/// привычный для RTS.
const CAMERA_BACK: f32 = 28.0;

/// Скорость панорамы, метров в секунду. Постоянная: после зума (3.2)
/// её придётся привязать к высоте камеры.
const PAN_SPEED: f32 = 30.0;

/// Ширина полосы у края окна, в которой курсор двигает камеру.
/// В логических пикселях: на экранах высокой плотности полоса
/// остаётся той же видимой ширины.
const EDGE_MARGIN: f32 = 8.0;

/// Точка на земле, на которую смотрит камера. Высота (Y) всегда 0,
/// пока нет рельефа (веха 4).
#[derive(Component)]
pub struct CameraFocus {
    pub point: Vec3,
}

/// Где стоит камера, когда она смотрит на эту точку.
pub fn camera_position(focus: Vec3) -> Vec3 {
    focus + Vec3::new(0.0, CAMERA_HEIGHT, CAMERA_BACK)
}

/// Создаёт камеру. Она смотрит в центр сцены сверху под углом.
/// Выполняется один раз при запуске.
pub fn setup(mut commands: Commands) {
    let focus = Vec3::ZERO;
    commands.spawn((
        Camera3d::default(),
        CameraFocus { point: focus },
        // Поворот задаётся здесь один раз. Панорама меняет только
        // положение, поэтому камера продолжает смотреть на фокус.
        Transform::from_translation(camera_position(focus)).looking_at(focus, Vec3::Y),
    ));
}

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

/// Фокус после панорамы в направлении `direction` в течение `seconds`.
/// Фокус не выходит за квадрат земли.
pub fn moved_focus(point: Vec3, direction: Vec2, seconds: f32) -> Vec3 {
    let distance = PAN_SPEED * seconds;
    // «Вверх по экрану» это -Z в Bevy.
    let moved = Vec3::new(
        point.x + direction.x * distance,
        point.y,
        point.z - direction.y * distance,
    );

    let limit = GROUND_SIZE / 2.0;
    Vec3::new(
        moved.x.clamp(-limit, limit),
        moved.y,
        moved.z.clamp(-limit, limit),
    )
}

/// Панорама. Работает каждый кадр.
pub fn pan(
    keys: Res<ButtonInput<KeyCode>>,
    real_time: Res<Time<Real>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut cameras: Query<(&mut CameraFocus, &mut Transform)>,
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

    let (mut focus, mut transform) = cameras
        .single_mut()
        .expect("pan: there must be exactly one camera");
    focus.point = moved_focus(focus.point, direction, real_time.delta_secs());
    transform.translation = camera_position(focus.point);
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::time::TimeUpdateStrategy;
    use std::time::Duration;

    // Сравнение `f32` через `==` в этих тестах законно: все числа
    // (0, 1, 15, 25, 0.125 и их произведения) хранятся точно.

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
        assert_eq!(at(9.0, 300.0), Vec2::ZERO);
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

    #[test]
    fn focus_moves_with_pan_speed() {
        // Полсекунды: 15 м, внутри земли.
        let right = moved_focus(Vec3::ZERO, Vec2::X, 0.5);
        assert_eq!(right, Vec3::new(PAN_SPEED * 0.5, 0.0, 0.0));

        // «Вверх по экрану» уменьшает Z.
        let up = moved_focus(Vec3::ZERO, Vec2::Y, 0.5);
        assert_eq!(up, Vec3::new(0.0, 0.0, -PAN_SPEED * 0.5));

        assert_eq!(moved_focus(right, Vec2::ZERO, 0.5), right);
    }

    #[test]
    fn focus_stops_at_the_edge_of_the_ground() {
        let limit = GROUND_SIZE / 2.0;
        // За 10 секунд фокус ушёл бы на 300 м.
        assert_eq!(moved_focus(Vec3::ZERO, Vec2::X, 10.0).x, limit);
        assert_eq!(moved_focus(Vec3::ZERO, -Vec2::X, 10.0).x, -limit);
        assert_eq!(moved_focus(Vec3::ZERO, Vec2::Y, 10.0).z, -limit);
        assert_eq!(moved_focus(Vec3::ZERO, -Vec2::Y, 10.0).z, limit);
    }

    /// Кадр длится 1/8 секунды: это число и сдвиг за кадр (3,75 м)
    /// хранятся в `f32` точно.
    const FRAME: Duration = Duration::from_millis(125);

    /// Приложение Bevy без окна: время, камера и система панорамы.
    /// Время за кадр задано вручную, тест не зависит от настоящих часов.
    fn test_app() -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME))
            // Плагина ввода нет: клавиши тест нажимает сам.
            .init_resource::<ButtonInput<KeyCode>>()
            .add_systems(Startup, setup)
            .add_systems(Update, pan);
        // Первый кадр: создаётся камера, Bevy запоминает начало отсчёта.
        app.update();
        app
    }

    /// Фокус, положение и поворот камеры.
    fn camera(app: &mut App) -> (Vec3, Vec3, Quat) {
        let mut query = app.world_mut().query::<(&CameraFocus, &Transform)>();
        let (focus, transform) = query.single(app.world()).expect("камера одна");
        (focus.point, transform.translation, transform.rotation)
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
