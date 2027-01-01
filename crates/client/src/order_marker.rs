//! Маркер приказа: кольцо на земле в точке, куда игрок отправил юниты.
//!
//! Маркер появляется в том же кадре, в котором игрок кликнул, и не ждёт
//! тика симуляции: между кликом и первым движением юнита проходит
//! до 33 мс, и без отклика управление ощущается вязким. Поэтому маркер
//! рисуется по точке клика, а не по состоянию мира. Ставит его
//! `orders::send_order`, когда приказ действительно отдан. Пока игрок
//! держит кнопку и приказа ещё нет, такое же кольцо рисует `order_drag.rs`.
//!
//! Кольцо за полсекунды сжимается к точке клика и исчезает: видно
//! и место, и момент приказа. Маркер один: новый приказ заменяет прежний.
//!
//! Время у маркера реальное (`Time<Real>`), как у камеры: на паузе он
//! виден и исчезает как обычно, ускорение симуляции его не торопит.
//!
//! Нарисован отладочными линиями, как кольца выделения, и так же лежит
//! на рельефе.

use bevy::prelude::*;

use crate::ground_height::ring_on_ground;
use crate::simulation::SimWorld;

/// Сколько секунд маркер виден.
pub const LIFETIME: f32 = 0.5;

/// Радиус кольца в момент клика, метры.
pub const START_RADIUS: f32 = 1.5;

/// Радиус кольца в конце жизни, метры. Не ноль: кольцо, сжавшееся
/// в точку, в последних кадрах было бы не видно.
const END_RADIUS: f32 = 0.3;

/// Цвет маркера: тот же зелёный, что у колец выделения.
const MARKER_COLOR: Color = Color::srgb(0.2, 1.0, 0.3);

/// Цвет маркера приказов атаки.
const ATTACK_COLOR: Color = Color::srgb(1.0, 0.25, 0.15);

/// Маркер последнего приказа.
#[derive(Resource, Default)]
pub struct OrderMarker {
    /// Точка приказа на земле в координатах Bevy. `None`: маркера нет.
    pub point: Option<Vec3>,
    /// Сколько секунд маркер уже виден. Имеет смысл, только пока
    /// `point` задан.
    pub age: f32,
    /// Приказ был атаковать или идти с атакой: маркер красный.
    pub is_attack: bool,
}

/// Цвет приказа на земле: красный, если он с атакой.
pub fn order_color(is_attack: bool) -> Color {
    if is_attack {
        ATTACK_COLOR
    } else {
        MARKER_COLOR
    }
}

/// Радиус кольца для маркера такого возраста (секунды). Равномерно
/// убывает от `START_RADIUS` до `END_RADIUS`. `None`: маркер отжил своё.
pub fn marker_radius(age: f32) -> Option<f32> {
    if age >= LIFETIME {
        return None;
    }
    // Какая часть жизни прошла: от 0 до 1.
    let fraction = age / LIFETIME;
    Some(START_RADIUS + (END_RADIUS - START_RADIUS) * fraction)
}

/// Рисует маркер. Работает каждый кадр после отправки приказа
/// и до `age`: в кадре приказа маркер виден в полном размере.
pub fn draw(order_marker: Res<OrderMarker>, sim_world: Res<SimWorld>, mut gizmos: Gizmos) {
    let point = match order_marker.point {
        Some(point) => point,
        None => return,
    };
    let radius = match marker_radius(order_marker.age) {
        Some(radius) => radius,
        // Маркер отжил своё; `age` уберёт его в этом же кадре.
        None => return,
    };

    let ring = ring_on_ground(&sim_world.world.map, point, radius);
    gizmos.linestrip(ring, order_color(order_marker.is_attack));
}

/// Старит маркер на время кадра и убирает его, когда жизнь кончилась.
/// Работает каждый кадр после `draw`.
pub fn age(real_time: Res<Time<Real>>, mut order_marker: ResMut<OrderMarker>) {
    if order_marker.point.is_none() {
        return;
    }
    order_marker.age += real_time.delta_secs();
    if order_marker.age >= LIFETIME {
        order_marker.point = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::time::TimeUpdateStrategy;
    use std::time::Duration;

    #[test]
    fn marker_starts_large_and_ends_small() {
        assert_eq!(marker_radius(0.0), Some(START_RADIUS));
        // Середина жизни: середина между 1,5 и 0,3.
        let middle = marker_radius(LIFETIME / 2.0).expect("маркер ещё жив");
        assert!((middle - 0.9).abs() < 1e-5, "{middle}");
        // Перед самым концом радиус почти дошёл до конечного.
        let last = marker_radius(LIFETIME - 0.001).expect("маркер ещё жив");
        assert!(last > END_RADIUS && last < END_RADIUS + 0.01, "{last}");
    }

    #[test]
    fn marker_only_shrinks_with_age() {
        let mut previous = marker_radius(0.0).expect("маркер жив");
        for step in 1..50 {
            let age = step as f32 * 0.01;
            let radius = marker_radius(age).expect("маркер ещё жив");
            assert!(radius < previous, "возраст {age}");
            previous = radius;
        }
    }

    #[test]
    fn after_its_lifetime_the_marker_has_no_radius() {
        assert_eq!(marker_radius(LIFETIME), None);
        assert_eq!(marker_radius(LIFETIME + 1.0), None);
    }

    /// Длина кадра в тестах: пять кадров это ровно жизнь маркера.
    const FRAME: Duration = Duration::from_millis(100);

    const POINT: Vec3 = Vec3::new(8.5, 0.0, -3.25);

    /// Приложение Bevy без окна: время и система `age`. Маркер стоит
    /// в `POINT` с возрастом 0, как сразу после приказа.
    fn test_app() -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME))
            .init_resource::<OrderMarker>()
            .add_systems(Update, age);
        // Первый кадр: Bevy запоминает начало отсчёта времени. Маркера
        // ещё нет, стареть нечему.
        app.update();
        app.world_mut().resource_mut::<OrderMarker>().point = Some(POINT);
        app
    }

    fn marker(app: &App) -> (Option<Vec3>, f32) {
        let order_marker = app.world().resource::<OrderMarker>();
        (order_marker.point, order_marker.age)
    }

    /// Проживает кадры, пока маркер не исчезнет, и возвращает их число.
    fn frames_until_gone(app: &mut App) -> u32 {
        let mut frames = 0;
        while marker(app).0.is_some() {
            app.update();
            frames += 1;
            assert!(frames <= 100, "маркер не исчез за 100 кадров");
        }
        frames
    }

    #[test]
    fn marker_ages_by_the_frame_time() {
        let mut app = test_app();
        app.update();
        let (point, age) = marker(&app);
        assert_eq!(point, Some(POINT));
        assert!((age - 0.1).abs() < 1e-5, "{age}");
    }

    #[test]
    fn marker_disappears_after_its_lifetime() {
        let mut app = test_app();
        // Пять кадров по 100 мс это 0,5 секунды. Сумма пяти `f32` по 0,1
        // может оказаться чуть меньше 0,5, тогда маркер уйдёт на шестом.
        let frames = frames_until_gone(&mut app);
        assert!(frames == 5 || frames == 6, "{frames}");
    }

    #[test]
    fn without_a_marker_nothing_changes() {
        let mut app = test_app();
        app.world_mut().resource_mut::<OrderMarker>().point = None;
        app.update();
        assert_eq!(marker(&app), (None, 0.0));
    }

    #[test]
    fn pause_and_simulation_speed_do_not_change_the_marker_time() {
        // На паузе.
        let mut paused = test_app();
        paused.world_mut().resource_mut::<Time<Virtual>>().pause();
        paused.update();
        assert!((marker(&paused).1 - 0.1).abs() < 1e-5);

        // При восьмикратной скорости симуляции.
        let mut fast = test_app();
        fast.world_mut()
            .resource_mut::<Time<Virtual>>()
            .set_relative_speed(8.0);
        fast.update();
        assert!((marker(&fast).1 - 0.1).abs() < 1e-5);
    }
}
