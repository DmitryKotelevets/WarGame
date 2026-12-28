//! Огонь винтовок и вспышки попаданий на экране.
//!
//! Винтовка снаряда не выпускает: в мире от её выстрела остаётся только
//! событие (`sim::event`). По событиям здесь появляются следы: тонкая линия
//! от стрелка к цели и звёздочка в точке попадания. Промах это линия
//! без звёздочки. Снаряды рисует `shell_view`, отсюда у них только
//! звёздочка. Настоящий вид выстрела и взрыва это веха 16.
//!
//! Событие живёт в мире один тик, а за кадр на ускорении проходит несколько
//! тиков. Поэтому события собираются в `FixedUpdate` сразу после каждого
//! шага, а рисуются в `Update`.
//!
//! След стареет по игровому времени: на паузе он остаётся на экране, и при
//! шаге по одному тику видно, кто стрелял. Рисуется он раньше, чем стареет,
//! поэтому хотя бы один кадр виден на любой скорости.

use bevy::prelude::*;
use sim::event::{Shot, WorldEvent};
use sim::tick::Tick;
use sim::world::World as SimState;

use crate::simulation::SimWorld;
use crate::unit_view::standing_position;

/// Сколько секунд виден след.
const LIFETIME: f32 = 0.1;

/// Цвет линии винтовки: жёлтый.
const TRACER_COLOR: Color = Color::srgb(1.0, 0.85, 0.3);

/// Цвет вспышки: оранжевый, чтобы отличалась от линий и снарядов.
const FLASH_COLOR: Color = Color::srgb(1.0, 0.45, 0.1);

/// Длина луча вспышки от центра, метры.
const FLASH_RADIUS: f32 = 0.8;

/// Толщина лучей вспышки в пикселях. У линий винтовок обычные 2.
const FLASH_WIDTH: f32 = 5.0;

/// Отдельная группа линий Bevy для вспышек: своя толщина, и рисуются они
/// поверх всего.
#[derive(Default, Reflect, GizmoConfigGroup)]
pub struct FlashGizmos;

/// Настройки группы `FlashGizmos` для `main.rs`.
pub fn flash_config() -> GizmoConfig {
    GizmoConfig {
        line: GizmoLineConfig {
            width: FLASH_WIDTH,
            ..default()
        },
        // -1 это «впереди всего». Винтовка попадает в центр юнита,
        // и без этого вспышку закрывала бы его же форма.
        depth_bias: -1.0,
        ..default()
    }
}

/// Линия от стрелка к цели.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Tracer {
    from: Vec3,
    to: Vec3,
    age: f32,
}

/// Вспышка в точке попадания.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Flash {
    position: Vec3,
    age: f32,
}

/// Следы боя, которые сейчас на экране.
#[derive(Resource, Default)]
pub struct CombatEffects {
    tracers: Vec<Tracer>,
    flashes: Vec<Flash>,
    /// Тик, события которого уже собраны. `FixedUpdate` может сработать
    /// и без шага мира: сценарий, дойдя до конца, стоит на месте.
    collected: Option<Tick>,
}

/// Превращает события последнего тика в следы. Работает в `FixedUpdate`
/// после шага мира.
pub fn collect(sim_world: Res<SimWorld>, mut effects: ResMut<CombatEffects>) {
    let world = &sim_world.world;
    if effects.collected == Some(world.tick) {
        return;
    }
    effects.collected = Some(world.tick);

    for event in &world.events {
        match event {
            WorldEvent::Shot(shot) => {
                if let Some(tracer) = tracer_of(world, shot) {
                    effects.tracers.push(tracer);
                }
            }
            WorldEvent::Hit(hit) => effects.flashes.push(Flash {
                position: standing_position(&world.map, hit.position),
                age: 0.0,
            }),
        }
    }
}

/// Линия выстрела. `None`: стреляли снарядом, его видно и так, или кого-то
/// из двоих уже нет в мире.
fn tracer_of(world: &SimState, shot: &Shot) -> Option<Tracer> {
    let shooter = world.units.get(shot.shooter)?;
    let target = world.units.get(shot.target)?;
    let weapon = world.game_data.weapon_of(shooter.kind)?;
    if weapon.shell_speed.is_some() {
        return None;
    }
    Some(Tracer {
        from: standing_position(&world.map, shot.from),
        to: standing_position(&world.map, target.position),
        age: 0.0,
    })
}

/// Рисует следы. Работает каждый кадр.
pub fn draw(effects: Res<CombatEffects>, mut lines: Gizmos, mut flash_lines: Gizmos<FlashGizmos>) {
    for tracer in &effects.tracers {
        lines.line(tracer.from, tracer.to, TRACER_COLOR);
    }
    for flash in &effects.flashes {
        // Три скрещённых отрезка: звёздочка видна с любой стороны.
        for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
            let ray = axis * FLASH_RADIUS;
            flash_lines.line(flash.position - ray, flash.position + ray, FLASH_COLOR);
        }
    }
}

/// Старит следы и убирает отжившие. Работает каждый кадр после `draw`.
/// `Res<Time>` в `Update` это игровое время: на паузе оно стоит.
pub fn age(time: Res<Time>, mut effects: ResMut<CombatEffects>) {
    let passed = time.delta_secs();
    for tracer in &mut effects.tracers {
        tracer.age += passed;
    }
    for flash in &mut effects.flashes {
        flash.age += passed;
    }
    effects.tracers.retain(|tracer| tracer.age < LIFETIME);
    effects.flashes.retain(|flash| flash.age < LIFETIME);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::advance;
    use bevy::time::TimeUpdateStrategy;
    use sim::map::Map;
    use sim::unit::{Side, UnitKind};
    use sim::vec2::Vec2Fixed;

    /// Приложение без окна: шаг мира и сбор событий. Кадр длится
    /// `ticks_per_frame` тиков. В мире двое стоят вплотную: безоружная
    /// цель и стрелок вида `kind`, который сам берёт её целью.
    fn test_app(kind: UnitKind, ticks_per_frame: u32) -> App {
        let mut world = sim::world::World::new(1, Map::new(8, 8));
        let (target_kind, target_stats) = match kind {
            UnitKind::Infantry => (UnitKind::Vehicle, &mut world.game_data.vehicle),
            UnitKind::Vehicle => (UnitKind::Infantry, &mut world.game_data.infantry),
        };
        target_stats.weapon = None;
        // Стреляет каждый тик.
        for weapon in &mut world.game_data.weapons {
            weapon.reload_ticks = 1;
        }
        world.create_unit(Vec2Fixed::from_ints(5, 5), kind, Side::First);
        world.create_unit(Vec2Fixed::from_ints(7, 5), target_kind, Side::Second);

        let tick_time = Time::<Fixed>::from_hz(f64::from(sim::TICKS_PER_SECOND));
        let frame = tick_time.timestep() * ticks_per_frame;
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(tick_time)
            .insert_resource(TimeUpdateStrategy::ManualDuration(frame))
            .insert_resource(SimWorld { world })
            .init_resource::<CombatEffects>()
            .add_systems(FixedUpdate, (advance, collect).chain());
        // Первый кадр Bevy только запоминает начало отсчёта времени.
        app.update();
        app
    }

    #[test]
    fn events_of_every_tick_of_a_long_frame_are_collected() {
        let mut app = test_app(UnitKind::Infantry, 4);
        // Первые кадры: стрелок замечает цель и начинает стрелять.
        for _ in 0..5 {
            app.update();
        }
        let before = app.world().resource::<CombatEffects>().tracers.len();
        app.update();
        let after = app.world().resource::<CombatEffects>().tracers.len();
        assert_eq!(after - before, 4);
    }

    #[test]
    fn rifle_draws_a_line_and_a_flash_and_a_cannon_only_a_flash() {
        for (kind, has_tracers) in [(UnitKind::Infantry, true), (UnitKind::Vehicle, false)] {
            let mut app = test_app(kind, 1);
            for _ in 0..60 {
                app.update();
            }
            let effects = app.world().resource::<CombatEffects>();
            assert_eq!(!effects.tracers.is_empty(), has_tracers, "{kind:?}");
            assert!(!effects.flashes.is_empty(), "{kind:?}");
            for tracer in &effects.tracers {
                // Ось y симуляции это -z, центр юнита на высоте 1 м.
                assert_eq!(tracer.from, Vec3::new(5.0, 1.0, -5.0));
                assert_eq!(tracer.to, Vec3::new(7.0, 1.0, -5.0));
            }
        }
    }

    #[test]
    fn one_tick_is_collected_once() {
        let mut app = App::new();
        let mut world = sim::world::World::new(1, Map::new(8, 8));
        let id = world.create_unit(Vec2Fixed::from_ints(5, 5), UnitKind::Infantry, Side::First);
        world.events.push(WorldEvent::Hit(sim::event::Hit {
            shooter: id,
            target: id,
            position: Vec2Fixed::from_ints(5, 5),
            damage: 1,
        }));
        app.insert_resource(SimWorld { world })
            .init_resource::<CombatEffects>()
            .add_systems(Update, collect);
        app.update();
        app.update();
        assert_eq!(app.world().resource::<CombatEffects>().flashes.len(), 1);
    }

    #[test]
    fn old_effects_disappear() {
        let mut app = App::new();
        let mut time = Time::<()>::default();
        time.advance_by(std::time::Duration::from_millis(40));
        app.insert_resource(time)
            .init_resource::<CombatEffects>()
            .add_systems(Update, age);
        let flash = Flash {
            position: Vec3::ZERO,
            age: 0.0,
        };
        let tracer = Tracer {
            from: Vec3::ZERO,
            to: Vec3::X,
            age: 0.0,
        };
        let mut effects = app.world_mut().resource_mut::<CombatEffects>();
        effects.flashes.push(flash);
        effects.tracers.push(tracer);
        // Три кадра по 40 мс: после второго след жив, после третьего нет.
        for expected in [1, 1, 0] {
            app.update();
            let effects = app.world().resource::<CombatEffects>();
            assert_eq!(effects.flashes.len(), expected);
            assert_eq!(effects.tracers.len(), expected);
        }
    }
}
