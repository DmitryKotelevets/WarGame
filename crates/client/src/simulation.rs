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
//! Пока нет ни карты, ни создания юнитов из игры (шаг 6.6), мир
//! начинается с пяти стоящих юнитов. Приказы им отдаёт игрок мышью
//! (модуль `orders`).
//!
//! Клавиши временные, до настраиваемых горячих клавиш (шаг 13.4):
//! пробел это пауза, точка это один шаг на паузе, `=` и `-` меняют
//! скорость.

use bevy::prelude::*;
use sim::vec2::Vec2Fixed;

/// Сид мира. Пока постоянный: выбор сида появится вместе с настройкой
/// матча (веха 18).
const SEED: u64 = 2026;

/// Сторона карты мира в клетках. Заглушка: клиент пока не читает файл
/// карты, поэтому мир создаётся с ровной картой этого размера
/// (128 на 128 м). Настоящую карту клиент получит в шаге 4.5.
const STUB_MAP_SIZE: u32 = 64;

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

/// Мир в начале игры: пять стоящих юнитов без приказов. Места выбраны
/// так, чтобы все были видны из начального положения камеры.
pub fn new_sim_world() -> SimWorld {
    let map = sim::map::Map::new(STUB_MAP_SIZE, STUB_MAP_SIZE);
    let mut world = sim::world::World::new(SEED, map);
    // Массив, а не константа: `Vec2Fixed::from_ints` нельзя вызвать
    // при объявлении `const`.
    let positions = [
        Vec2Fixed::from_ints(-15, -5),
        Vec2Fixed::from_ints(-10, -5),
        Vec2Fixed::from_ints(-5, -5),
        Vec2Fixed::from_ints(-10, 0),
        Vec2Fixed::from_ints(-5, 0),
    ];
    for position in positions {
        world.units.spawn(position);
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
pub fn advance(mut sim_world: ResMut<SimWorld>) {
    sim_world.world.step();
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
    fn new_world_has_five_standing_units_in_different_places() {
        let mut sim_world = new_sim_world();
        assert_eq!(sim_world.world.tick, Tick::ZERO);
        assert_eq!(sim_world.world.commands.len(), 0);

        let units: Vec<Unit> = sim_world.world.units.iter().copied().collect();
        assert_eq!(units.len(), 5);
        for (index, unit) in units.iter().enumerate() {
            assert_eq!(unit.move_target, None);
            for other in &units[index + 1..] {
                assert_ne!(unit.position, other.position);
            }
        }

        // Никто никуда не едет: после шага все на своих местах.
        sim_world.world.step();
        let after: Vec<Unit> = sim_world.world.units.iter().copied().collect();
        assert_eq!(after, units);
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
            .insert_resource(new_sim_world())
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
