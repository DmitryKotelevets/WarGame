//! Зум и поворот камеры.
//!
//! Зум меняет расстояние от камеры до фокуса (`CameraRig::distance`),
//! поворот меняет угол вокруг вертикали (`CameraRig::yaw`). Фокус
//! остаётся на месте: камера ходит вокруг точки в центре экрана.
//! Саму камеру ставит `camera::place`.
//!
//! Всё доступно с клавиатуры: средняя кнопка мыши есть не везде
//! (трекпад ноутбука), см. `docs/design.md`. Колесо и прокрутка двумя
//! пальцами это удобство для зума.
//!
//! Зум умножает расстояние, а не прибавляет к нему: шаг ощущается
//! одинаково вблизи и вдали.
//!
//! Клавиши временные, до настраиваемых горячих клавиш (шаг 13.4):
//! Q и E поворачивают, R приближает, F отдаляет.

use std::f32::consts::{FRAC_PI_2, TAU};

use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;

use crate::camera::CameraRig;

/// Ближе этого камера не подходит (доля исходного расстояния).
const MIN_DISTANCE: f32 = 0.4;

/// Дальше этого камера не отходит.
const MAX_DISTANCE: f32 = 2.0;

/// Зум клавишей: во столько раз меняется расстояние за секунду.
const KEY_ZOOM_PER_SECOND: f32 = 2.0;

/// Зум колесом: на это число умножается расстояние за одну строку
/// прокрутки, то есть один щелчок колеса приближает на 10 %.
const WHEEL_ZOOM_PER_LINE: f32 = 0.9;

/// Трекпад сообщает прокрутку в пикселях, колесо в строках. Столько
/// пикселей считается одной строкой.
const PIXELS_PER_LINE: f32 = 20.0;

/// Скорость поворота: четверть оборота в секунду. `FRAC_PI_2` это
/// число пи, делённое на 2, то есть 90 градусов в радианах.
const TURN_SPEED: f32 = FRAC_PI_2;

/// Направление поворота от клавиш: Q это +1, E это -1.
pub fn turn_direction(keys: &ButtonInput<KeyCode>) -> f32 {
    let mut direction = 0.0;
    if keys.pressed(KeyCode::KeyQ) {
        direction += 1.0;
    }
    if keys.pressed(KeyCode::KeyE) {
        direction -= 1.0;
    }
    direction
}

/// Направление зума от клавиш: F это +1 (дальше), R это -1 (ближе).
pub fn zoom_key_direction(keys: &ButtonInput<KeyCode>) -> f32 {
    let mut direction = 0.0;
    if keys.pressed(KeyCode::KeyF) {
        direction += 1.0;
    }
    if keys.pressed(KeyCode::KeyR) {
        direction -= 1.0;
    }
    direction
}

/// Прокрутка в строках, в каких бы единицах она ни пришла.
pub fn scroll_lines(unit: MouseScrollUnit, amount: f32) -> f32 {
    match unit {
        MouseScrollUnit::Line => amount,
        MouseScrollUnit::Pixel => amount / PIXELS_PER_LINE,
    }
}

/// Расстояние после зума. `key_direction` из `zoom_key_direction`,
/// `lines` это прокрутка за кадр в строках: положительная (от себя)
/// приближает. Результат остаётся в пределах.
pub fn zoomed(distance: f32, key_direction: f32, lines: f32, seconds: f32) -> f32 {
    // `powf` это возведение в дробную степень. За полсекунды расстояние
    // меняется в корень из двух раз, за две половины ровно вдвое:
    // результат не зависит от частоты кадров.
    let by_key = KEY_ZOOM_PER_SECOND.powf(key_direction * seconds);
    let by_wheel = WHEEL_ZOOM_PER_LINE.powf(lines);
    (distance * by_key * by_wheel).clamp(MIN_DISTANCE, MAX_DISTANCE)
}

/// Угол после поворота. Остаётся в пределах одного оборота: иначе
/// за долгую игру он рос бы без конца и терял точность.
pub fn turned(yaw: f32, direction: f32, seconds: f32) -> f32 {
    // `rem_euclid` это остаток от деления, который не бывает
    // отрицательным: -0.1 превращается в «оборот без 0.1».
    (yaw + direction * TURN_SPEED * seconds).rem_euclid(TAU)
}

/// Зум и поворот. Работает каждый кадр.
pub fn zoom_and_turn(
    keys: Res<ButtonInput<KeyCode>>,
    scroll: Res<AccumulatedMouseScroll>,
    real_time: Res<Time<Real>>,
    mut rigs: Query<&mut CameraRig>,
) {
    let seconds = real_time.delta_secs();
    // В `AccumulatedMouseScroll` лежит сумма прокрутки за этот кадр;
    // `delta.y` это прокрутка по вертикали.
    let lines = scroll_lines(scroll.unit, scroll.delta.y);

    let mut rig = rigs
        .single_mut()
        .expect("zoom_and_turn: there must be exactly one camera");
    rig.distance = zoomed(rig.distance, zoom_key_direction(&keys), lines, seconds);
    rig.yaw = turned(rig.yaw, turn_direction(&keys), seconds);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::{camera_offset, place, setup};
    use bevy::time::TimeUpdateStrategy;
    use std::f32::consts::FRAC_PI_4;
    use std::time::Duration;

    /// Сравнение с допуском: степени и углы в `f32` не точны.
    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    fn keys_with(pressed: &[KeyCode]) -> ButtonInput<KeyCode> {
        let mut keys = ButtonInput::<KeyCode>::default();
        for key in pressed {
            keys.press(*key);
        }
        keys
    }

    #[test]
    fn q_and_e_turn_in_opposite_directions() {
        assert_eq!(turn_direction(&keys_with(&[])), 0.0);
        assert_eq!(turn_direction(&keys_with(&[KeyCode::KeyQ])), 1.0);
        assert_eq!(turn_direction(&keys_with(&[KeyCode::KeyE])), -1.0);
        let both = keys_with(&[KeyCode::KeyQ, KeyCode::KeyE]);
        assert_eq!(turn_direction(&both), 0.0);
    }

    #[test]
    fn r_zooms_in_and_f_zooms_out() {
        assert_eq!(zoom_key_direction(&keys_with(&[])), 0.0);
        assert_eq!(zoom_key_direction(&keys_with(&[KeyCode::KeyR])), -1.0);
        assert_eq!(zoom_key_direction(&keys_with(&[KeyCode::KeyF])), 1.0);
        let both = keys_with(&[KeyCode::KeyR, KeyCode::KeyF]);
        assert_eq!(zoom_key_direction(&both), 0.0);
    }

    #[test]
    fn pixels_are_converted_to_lines() {
        assert_eq!(scroll_lines(MouseScrollUnit::Line, 3.0), 3.0);
        assert_eq!(scroll_lines(MouseScrollUnit::Pixel, 60.0), 3.0);
        assert_eq!(scroll_lines(MouseScrollUnit::Pixel, -20.0), -1.0);
    }

    #[test]
    fn a_second_with_a_key_changes_the_distance_twice() {
        assert!(close(zoomed(1.0, -1.0, 0.0, 1.0), 0.5));
        assert!(close(zoomed(1.0, 1.0, 0.0, 1.0), 2.0));
    }

    #[test]
    fn key_zoom_does_not_depend_on_frame_rate() {
        let mut distance = 1.0;
        for _ in 0..10 {
            distance = zoomed(distance, -1.0, 0.0, 0.1);
        }
        assert!(close(distance, 0.5), "{distance}");
    }

    #[test]
    fn one_wheel_line_is_ten_percent() {
        assert!(close(zoomed(1.0, 0.0, 1.0, 0.0), 0.9));
        // Прокрутка к себе отдаляет на тот же шаг.
        assert!(close(zoomed(0.9, 0.0, -1.0, 0.0), 1.0));
    }

    #[test]
    fn distance_stays_within_limits() {
        assert_eq!(zoomed(0.5, -1.0, 0.0, 1.0), MIN_DISTANCE);
        assert_eq!(zoomed(1.5, 1.0, 0.0, 1.0), MAX_DISTANCE);
        assert_eq!(zoomed(1.0, 0.0, 100.0, 0.0), MIN_DISTANCE);
        assert_eq!(zoomed(1.0, 0.0, -100.0, 0.0), MAX_DISTANCE);
    }

    #[test]
    fn without_input_the_distance_does_not_change() {
        assert_eq!(zoomed(1.0, 0.0, 0.0, 0.5), 1.0);
        assert_eq!(zoomed(1.7, 0.0, 0.0, 0.5), 1.7);
    }

    #[test]
    fn a_second_of_turning_is_a_quarter_turn() {
        assert!(close(turned(0.0, 1.0, 1.0), FRAC_PI_2));
        assert_eq!(turned(1.0, 0.0, 1.0), 1.0);
    }

    #[test]
    fn yaw_stays_within_one_turn() {
        // Назад от нуля: три четверти оборота, а не минус четверть.
        assert!(close(turned(0.0, -1.0, 1.0), TAU - FRAC_PI_2));
        // Вперёд через полный оборот: снова около нуля.
        assert!(close(turned(TAU - 0.1, 1.0, 1.0), FRAC_PI_2 - 0.1));
    }

    /// Кадр длится 1/8 секунды, четыре кадра это полсекунды.
    const FRAME: Duration = Duration::from_millis(125);

    /// Приложение Bevy без окна: время, камера, зум с поворотом
    /// и расстановка. Время за кадр задано вручную.
    fn test_app() -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME))
            // Плагина ввода нет: клавиши и прокрутку тест задаёт сам.
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<AccumulatedMouseScroll>()
            .add_systems(Startup, setup)
            .add_systems(Update, (zoom_and_turn, place).chain());
        // Первый кадр: создаётся камера, Bevy запоминает начало отсчёта.
        app.update();
        app
    }

    /// Фокус, расстояние, угол и положение камеры.
    fn camera(app: &mut App) -> (Vec3, f32, f32, Vec3) {
        let mut query = app.world_mut().query::<(&CameraRig, &Transform)>();
        let (rig, transform) = query.single(app.world()).expect("камера одна");
        (rig.focus, rig.distance, rig.yaw, transform.translation)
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

    #[test]
    fn held_q_turns_the_camera_around_the_focus() {
        let mut app = test_app();
        press(&mut app, KeyCode::KeyQ);
        run_frames(&mut app, 4);

        let (focus, distance, yaw, position) = camera(&mut app);
        assert_eq!(focus, Vec3::ZERO);
        assert_eq!(distance, 1.0);
        // Полсекунды это 45 градусов.
        assert!(close(yaw, FRAC_PI_4), "{yaw}");
        // Камера стоит там, куда её ставит этот угол.
        let expected = camera_offset(1.0, yaw);
        assert!((position - expected).length() < 1e-4);
        // И это не исходное место.
        assert!(position.x > 10.0);
    }

    #[test]
    fn held_r_brings_the_camera_closer() {
        let mut app = test_app();
        press(&mut app, KeyCode::KeyR);
        run_frames(&mut app, 4);

        let (_, distance, yaw, position) = camera(&mut app);
        // Полсекунды: в корень из двух раз ближе.
        assert!(close(distance, 0.5_f32.sqrt()), "{distance}");
        assert_eq!(yaw, 0.0);
        assert!((position - camera_offset(distance, 0.0)).length() < 1e-4);
    }

    #[test]
    fn scroll_brings_the_camera_closer() {
        let mut app = test_app();
        // Один кадр с двумя строками прокрутки. В настоящем клиенте
        // ресурс обнуляет плагин ввода в начале каждого кадра.
        *app.world_mut().resource_mut::<AccumulatedMouseScroll>() = AccumulatedMouseScroll {
            unit: MouseScrollUnit::Line,
            delta: Vec2::new(0.0, 2.0),
        };
        app.update();
        *app.world_mut().resource_mut::<AccumulatedMouseScroll>() =
            AccumulatedMouseScroll::default();
        run_frames(&mut app, 3);

        let (_, distance, _, position) = camera(&mut app);
        assert!(close(distance, 0.81), "{distance}");
        assert!((position - camera_offset(distance, 0.0)).length() < 1e-4);
    }

    #[test]
    fn zoom_and_turn_work_while_the_simulation_is_paused() {
        let mut app = test_app();
        app.world_mut().resource_mut::<Time<Virtual>>().pause();

        press(&mut app, KeyCode::KeyQ);
        press(&mut app, KeyCode::KeyF);
        run_frames(&mut app, 4);

        let (_, distance, yaw, _) = camera(&mut app);
        assert!(close(yaw, FRAC_PI_4), "{yaw}");
        assert!(close(distance, 2.0_f32.sqrt()), "{distance}");
    }

    #[test]
    fn simulation_speed_does_not_change_zoom_and_turn_speed() {
        let mut app = test_app();
        app.world_mut()
            .resource_mut::<Time<Virtual>>()
            .set_relative_speed(8.0);

        press(&mut app, KeyCode::KeyQ);
        press(&mut app, KeyCode::KeyF);
        run_frames(&mut app, 4);

        let (_, distance, yaw, _) = camera(&mut app);
        assert!(close(yaw, FRAC_PI_4), "{yaw}");
        assert!(close(distance, 2.0_f32.sqrt()), "{distance}");
    }
}
