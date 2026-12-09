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
//! Пока нет ни карты, ни выделения мышью, мир начинается с одного
//! юнита, и Enter гоняет его между двумя точками. Приказ идёт через
//! `World::schedule_command`, как пойдут все будущие приказы игрока.
//!
//! Клавиши временные, до настраиваемых горячих клавиш (шаг 13.4):
//! пробел это пауза, точка это один шаг на паузе, `=` и `-` меняют
//! скорость, Enter отдаёт приказ.

use bevy::prelude::*;
use sim::command::Command;
use sim::tick::Tick;
use sim::unit::{Unit, UnitId};
use sim::vec2::Vec2Fixed;

/// Сид мира. Пока постоянный: выбор сида появится вместе с настройкой
/// матча (веха 18).
const SEED: u64 = 2026;

/// Обычная скорость: виртуальное время идёт как реальное.
const MIN_SPEED: f32 = 1.0;

/// Самое большое ускорение. Скорости идут удвоением: 1, 2, 4, 8.
/// Степени двойки представимы в `f32` точно, поэтому сравнения
/// и печать скорости не страдают от округления.
const MAX_SPEED: f32 = 8.0;

/// На этом тике юнит получает первый приказ: через секунду после
/// запуска, чтобы успеть увидеть его стоящим.
const FIRST_ORDER_TICK: u32 = 30;

/// Где юнит стоит в начале. Это функция, а не константа:
/// `Vec2Fixed::from_ints` нельзя вызвать при объявлении `const`.
pub fn near_point() -> Vec2Fixed {
    Vec2Fixed::from_ints(-15, -5)
}

/// Куда его шлёт первый приказ. Вторая из двух точек, между которыми
/// юнит ездит по Enter.
pub fn far_point() -> Vec2Fixed {
    Vec2Fixed::from_ints(15, 10)
}

/// Мир симуляции, единственный на весь клиент.
///
/// Имя типа записано полностью (`sim::world::World`), потому что
/// в `bevy::prelude` есть свой `World`: хранилище самого Bevy.
#[derive(Resource)]
pub struct SimWorld {
    pub world: sim::world::World,
    /// Юнит, которым управляет Enter. Временное поле: уйдёт, когда
    /// появится выделение мышью (веха 3).
    pub demo_unit: UnitId,
}

/// Мир в начале игры: один юнит и один приказ ему.
pub fn new_sim_world() -> SimWorld {
    let mut world = sim::world::World::new(SEED);
    let demo_unit = world.units.spawn(near_point());
    world.schedule_command(
        Tick::from_raw(FIRST_ORDER_TICK),
        Command::MoveTo {
            unit: demo_unit,
            target: far_point(),
        },
    );
    SimWorld { world, demo_unit }
}

/// Мир, с которого начинает клиент: `new_sim_world` и ещё четыре
/// стоящих юнита рядом с первым, чтобы было что выделять рамкой.
/// Временная функция: в шаге 3.6 уйдёт вместе с `demo_unit` и Enter.
pub fn start_sim_world() -> SimWorld {
    let mut sim_world = new_sim_world();
    let extra_positions = [
        Vec2Fixed::from_ints(-10, -5),
        Vec2Fixed::from_ints(-5, -5),
        Vec2Fixed::from_ints(-10, 0),
        Vec2Fixed::from_ints(-5, 0),
    ];
    for position in extra_positions {
        sim_world.world.units.spawn(position);
    }
    sim_world
}

/// Куда Enter отправит юнит: в ту из двух точек, куда он сейчас не едет
/// и где не стоит.
pub fn next_demo_target(unit: &Unit) -> Vec2Fixed {
    // Юнит «связан с дальней точкой», если едет в неё или уже приехал.
    let bound_for_far = match unit.move_target {
        Some(target) => target == far_point(),
        None => unit.position == far_point(),
    };
    if bound_for_far {
        near_point()
    } else {
        far_point()
    }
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

/// Enter: приказ юниту ехать в другую точку. Работает каждый кадр.
pub fn order_move(keys: Res<ButtonInput<KeyCode>>, mut sim_world: ResMut<SimWorld>) {
    if !keys.just_pressed(KeyCode::Enter) {
        return;
    }

    let unit_id = sim_world.demo_unit;
    let target = match sim_world.world.units.get(unit_id) {
        Some(unit) => next_demo_target(unit),
        // Гибели юнитов ещё нет. Когда появится, это место обязано
        // измениться, поэтому паника, а не тихий выход.
        None => panic!("order_move: the demo unit is gone"),
    };

    // Приказ на текущий тик: его применит ближайший `step()`.
    let tick = sim_world.world.tick;
    let command = Command::MoveTo {
        unit: unit_id,
        target,
    };
    sim_world.world.schedule_command(tick, command);
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::time::TimeUpdateStrategy;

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
    fn new_world_has_one_unit_and_one_order() {
        let sim_world = new_sim_world();
        assert_eq!(sim_world.world.tick, Tick::ZERO);
        assert_eq!(sim_world.world.units.len(), 1);
        assert_eq!(sim_world.world.commands.len(), 1);

        let unit = demo_unit(&sim_world);
        assert_eq!(unit.position, near_point());
        assert_eq!(unit.move_target, None);
    }

    /// Юнит, которым управляет Enter.
    #[test]
    fn start_world_has_five_units_in_different_places() {
        let sim_world = start_sim_world();
        let units: Vec<Unit> = sim_world.world.units.iter().copied().collect();
        assert_eq!(units.len(), 5);
        // Первый юнит это тот, которым управляет Enter.
        assert_eq!(units[0].id, sim_world.demo_unit);
        assert_eq!(units[0].position, near_point());
        for (index, unit) in units.iter().enumerate() {
            for other in &units[index + 1..] {
                assert_ne!(unit.position, other.position);
            }
        }
    }

    fn demo_unit(sim_world: &SimWorld) -> Unit {
        *sim_world
            .world
            .units
            .get(sim_world.demo_unit)
            .expect("юнит существует")
    }

    #[test]
    fn first_order_brings_the_unit_exactly_to_the_far_point() {
        let mut sim_world = new_sim_world();

        // До приказа юнит стоит.
        for _ in 0..FIRST_ORDER_TICK {
            sim_world.world.step();
        }
        assert_eq!(demo_unit(&sim_world).position, near_point());

        // Считаем шаги до прибытия. Путь это корень из 30² + 15², около
        // 33,54; при скорости 1/4 за тик это 135 шагов.
        let mut steps = 0;
        while demo_unit(&sim_world).position != far_point() {
            sim_world.world.step();
            steps += 1;
            assert!(steps <= 200, "юнит не доехал за 200 шагов");
        }
        assert_eq!(steps, 135);
        assert_eq!(demo_unit(&sim_world).move_target, None);
    }

    #[test]
    fn next_target_is_the_point_the_unit_is_not_bound_for() {
        let mut unit = demo_unit(&new_sim_world());

        // Стоит в ближней точке.
        assert_eq!(next_demo_target(&unit), far_point());
        // Едет в дальнюю.
        unit.move_target = Some(far_point());
        assert_eq!(next_demo_target(&unit), near_point());
        // Приехал в дальнюю.
        unit.position = far_point();
        unit.move_target = None;
        assert_eq!(next_demo_target(&unit), near_point());
        // Едет обратно в ближнюю.
        unit.move_target = Some(near_point());
        assert_eq!(next_demo_target(&unit), far_point());
    }

    /// Приложение Bevy без окна: только время, расписания и две системы
    /// этого модуля. Каждый `app.update()` это один кадр, и время за кадр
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
            .add_systems(Update, (controls, order_move));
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
    fn enter_orders_the_unit_to_the_other_point() {
        let mut app = test_app();
        app.update();

        // Приказ применяется шагом следующего кадра.
        frame_with_key(&mut app, KeyCode::Enter);
        app.update();
        let unit = demo_unit(app.world().resource::<SimWorld>());
        assert_eq!(unit.move_target, Some(far_point()));

        frame_with_key(&mut app, KeyCode::Enter);
        app.update();
        let unit = demo_unit(app.world().resource::<SimWorld>());
        assert_eq!(unit.move_target, Some(near_point()));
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
