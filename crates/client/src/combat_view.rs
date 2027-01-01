//! Огонь винтовок и вспышки попаданий на экране.
//!
//! Винтовка снаряда не выпускает: в мире от её выстрела остаётся только
//! событие (`sim::event`). По событиям здесь появляются следы: тонкая линия
//! от стрелка к цели и звёздочка в точке попадания. Промах это линия
//! без звёздочки. Пробившее броню попадание оранжевое, не пробившее
//! голубое и мельче: видно, что стрелять в эту сторону почти без толку.
//! На месте погибшего звёздочка крупнее и держится дольше. Выбитый модуль
//! это пурпурная звёздочка посередине машины; какой именно модуль выбит,
//! говорит значок над ней (`module_badges`).
//! Снаряды рисует `shell_view`, отсюда у них только
//! звёздочка, а у навесного ещё кольцо на земле по радиусу взрыва. Настоящий
//! вид выстрела и взрыва это веха 16.
//!
//! Событие живёт в мире один тик, а за кадр на ускорении проходит несколько
//! тиков. Поэтому события собираются в `FixedUpdate` сразу после каждого
//! шага, а рисуются в `Update`.
//!
//! След стареет по игровому времени: на паузе он остаётся на экране, и при
//! шаге по одному тику видно, кто стрелял. Рисуется он раньше, чем стареет,
//! поэтому хотя бы один кадр виден на любой скорости.

use bevy::prelude::*;
use sim::event::{Exploded, Hit, ModuleBroken, Shot, WorldEvent};
use sim::tick::Tick;
use sim::unit::{Unit, UnitId};
use sim::vec2::Vec2Fixed;
use sim::world::World as SimState;

use crate::ground_height::ring_on_ground;
use crate::simulation::SimWorld;
use crate::soldier_view::{shot_turn, soldier_point};
use crate::unit_view::{fixed_to_f32, standing_position};

/// Сколько секунд видна линия винтовки.
const LIFETIME: f32 = 0.1;

/// Сколько секунд видна вспышка попадания. Дольше линии: за 0,1 секунды
/// не разглядеть цвет.
const HIT_LIFETIME: f32 = 0.25;

/// Сколько секунд видна вспышка гибели.
const DEATH_LIFETIME: f32 = 0.3;

/// Сколько секунд видна вспышка «модуль выбит». Дольше остальных: событие
/// редкое и важное, его нельзя пропустить.
const MODULE_LIFETIME: f32 = 0.6;

/// Сколько секунд видно кольцо взрыва.
const BLAST_LIFETIME: f32 = 0.5;

/// Цвет линии винтовки: жёлтый.
const TRACER_COLOR: Color = Color::srgb(1.0, 0.85, 0.3);

/// Цвет вспышки, если броня пробита, и вспышки гибели: оранжевый, чтобы
/// отличалась от линий и снарядов.
const FLASH_COLOR: Color = Color::srgb(1.0, 0.45, 0.1);

/// Цвет вспышки, если броня не пробита: бледно-голубой.
const BLOCKED_COLOR: Color = Color::srgb(0.65, 0.85, 1.0);

/// Цвет вспышки «модуль выбит»: пурпурный, больше ни у чего в бою его нет.
const MODULE_COLOR: Color = Color::srgb(1.0, 0.2, 0.9);

/// Длина луча вспышки от центра, метры.
const FLASH_RADIUS: f32 = 0.8;

/// То же, если броня не пробита.
const BLOCKED_RADIUS: f32 = 0.4;

/// То же у вспышки гибели: больше самого юнита.
const DEATH_RADIUS: f32 = 2.5;

/// То же, если выбит модуль: больше попадания, меньше гибели.
const MODULE_RADIUS: f32 = 1.5;

/// Толщина лучей вспышки в пикселях. У линий винтовок обычные 2.
const FLASH_WIDTH: f32 = 5.0;

/// Отдельная группа линий Bevy для вспышек: своя толщина, и рисуются они
/// поверх всего. Ею же рисует отметки попаданий слой брони (`armor_debug`).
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
    shooter: UnitId,
    from: Vec3,
    to: Vec3,
    age: f32,
}

/// Вспышка: попадание, выбитый модуль или гибель. Они отличаются цветом, размером
/// и временем.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Flash {
    position: Vec3,
    color: Color,
    radius: f32,
    lifetime: f32,
    age: f32,
}

/// Кольцо на земле в месте взрыва: его радиус это радиус взрыва.
#[derive(Clone, PartialEq, Debug)]
struct BlastRing {
    points: Vec<Vec3>,
    age: f32,
}

/// Следы боя, которые сейчас на экране.
#[derive(Resource, Default)]
pub struct CombatEffects {
    tracers: Vec<Tracer>,
    flashes: Vec<Flash>,
    blasts: Vec<BlastRing>,
    /// Тик, события которого уже собраны. `FixedUpdate` может сработать
    /// и без шага мира: сценарий, дойдя до конца, стоит на месте.
    collected: Option<Tick>,
}

#[cfg(test)]
impl CombatEffects {
    /// Нет ни следов, ни памяти о собранном тике. Для теста рестарта.
    pub fn is_empty(&self) -> bool {
        self.tracers.is_empty()
            && self.flashes.is_empty()
            && self.blasts.is_empty()
            && self.collected.is_none()
    }
}

/// Превращает события последнего тика в следы. Работает в `FixedUpdate`
/// после шага мира.
pub fn collect(sim_world: Res<SimWorld>, mut effects: ResMut<CombatEffects>) {
    let world = &sim_world.world;
    if effects.collected == Some(world.tick) {
        return;
    }
    effects.collected = Some(world.tick);
    // Всё после этого места это линии нынешнего тика.
    let old_tracers = effects.tracers.len();

    for event in &world.events {
        match event {
            WorldEvent::Shot(shot) => {
                if let Some(tracer) = tracer_of(world, shot) {
                    effects.tracers.push(tracer);
                }
            }
            WorldEvent::Exploded(exploded) => effects.blasts.push(blast_ring(world, exploded)),
            WorldEvent::Hit(hit) => {
                let mut flash = hit_flash(world, hit);
                // Попадания винтовок идут в списке после всех выстрелов
                // тика. Пуля попала в того бойца, к которому шла линия.
                for tracer in &effects.tracers[old_tracers..] {
                    if tracer.shooter == hit.shooter {
                        flash.position = tracer.to;
                    }
                }
                effects.flashes.push(flash);
            }
            WorldEvent::ModuleBroken(broken) => {
                if let Some(flash) = module_flash(world, broken) {
                    effects.flashes.push(flash);
                }
            }
            WorldEvent::Died(died) => effects.flashes.push(Flash {
                position: standing_position(&world.map, died.position),
                color: FLASH_COLOR,
                radius: DEATH_RADIUS,
                lifetime: DEATH_LIFETIME,
                age: 0.0,
            }),
        }
    }
}

/// Кольцо взрыва. Оно есть и при промахе: по нему видно, куда лёг снаряд
/// и кого мог задеть.
fn blast_ring(world: &SimState, exploded: &Exploded) -> BlastRing {
    let center = standing_position(&world.map, exploded.position);
    BlastRing {
        points: ring_on_ground(&world.map, center, fixed_to_f32(exploded.radius)),
        age: 0.0,
    }
}

/// Вспышка попадания: по ней видно, пробита ли броня.
fn hit_flash(world: &SimState, hit: &Hit) -> Flash {
    let (color, radius) = if hit.strike.is_pierced {
        (FLASH_COLOR, FLASH_RADIUS)
    } else {
        (BLOCKED_COLOR, BLOCKED_RADIUS)
    };
    Flash {
        position: standing_position(&world.map, hit.position),
        color,
        radius,
        lifetime: HIT_LIFETIME,
        age: 0.0,
    }
}

/// Вспышка «модуль выбит» посередине машины. `None`: в этом же тике машину
/// убило другое попадание, в мире её уже нет, и видна вспышка гибели.
fn module_flash(world: &SimState, broken: &ModuleBroken) -> Option<Flash> {
    let unit = world.units.get(broken.unit)?;
    Some(Flash {
        position: standing_position(&world.map, unit.position),
        color: MODULE_COLOR,
        radius: MODULE_RADIUS,
        lifetime: MODULE_LIFETIME,
        age: 0.0,
    })
}

/// Линия выстрела. `None`: стреляли снарядом, его видно и так.
///
/// У отряда линия начинается у живого бойца, чья очередь стрелять,
/// и кончается тоже у бойца, а не посреди строя (`soldier_view`). И стрелок,
/// и цель могли погибнуть в этом же тике, тогда в мире их уже нет: для них
/// берётся место из события.
fn tracer_of(world: &SimState, shot: &Shot) -> Option<Tracer> {
    let weapon = world.game_data.weapon_of(shot.shooter_kind)?;
    if weapon.shell_speed.is_some() {
        return None;
    }
    let shooter = world.units.get(shot.shooter);
    let target = world.units.get(shot.target);
    let turn = match shooter {
        Some(shooter) => shot_turn(world, shooter),
        None => 0,
    };
    let end_of = |unit: Option<&Unit>, place: Vec2Fixed| match unit
        .and_then(|unit| soldier_point(world, unit, turn))
    {
        Some(point) => point,
        None => standing_position(&world.map, place),
    };
    Some(Tracer {
        shooter: shot.shooter,
        from: end_of(shooter, shot.from),
        to: end_of(target, shot.to),
        age: 0.0,
    })
}

/// Рисует следы. Работает каждый кадр.
pub fn draw(effects: Res<CombatEffects>, mut lines: Gizmos, mut flash_lines: Gizmos<FlashGizmos>) {
    for tracer in &effects.tracers {
        lines.line(tracer.from, tracer.to, TRACER_COLOR);
    }
    for blast in &effects.blasts {
        // `clone`: линия забирает точки себе, а кольцо живёт ещё много кадров.
        flash_lines.linestrip(blast.points.clone(), FLASH_COLOR);
    }
    for flash in &effects.flashes {
        // Три скрещённых отрезка: звёздочка видна с любой стороны.
        for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
            let ray = axis * flash.radius;
            flash_lines.line(flash.position - ray, flash.position + ray, flash.color);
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
    for blast in &mut effects.blasts {
        blast.age += passed;
    }
    effects.tracers.retain(|tracer| tracer.age < LIFETIME);
    effects.flashes.retain(|flash| flash.age < flash.lifetime);
    effects.blasts.retain(|blast| blast.age < BLAST_LIFETIME);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::advance;
    use bevy::time::TimeUpdateStrategy;
    use sim::map::Map;
    use sim::unit::{Side, UnitKind};

    /// Приложение без окна: шаг мира и сбор событий. Кадр длится
    /// `ticks_per_frame` тиков. В мире двое стоят вплотную: безоружная
    /// цель и стрелок вида `kind`, который сам берёт её целью.
    fn test_app(kind: UnitKind, ticks_per_frame: u32) -> App {
        let mut world = sim::world::World::new(1, Map::new(8, 8));
        let (target_kind, target_stats) = match kind {
            UnitKind::Infantry => (UnitKind::Vehicle, &mut world.game_data.vehicle),
            UnitKind::Vehicle | UnitKind::Artillery => {
                (UnitKind::Infantry, &mut world.game_data.infantry)
            }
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
    fn squads_shoot_from_every_soldier_and_hit_soldiers() {
        let mut app = test_app(UnitKind::Infantry, 1);
        let world = &mut app.world_mut().resource_mut::<SimWorld>().world;
        world.game_data.use_squads();
        for unit in world.units.iter_mut() {
            unit.health = world.game_data.unit_stats(unit.kind).max_health;
        }
        for _ in 0..90 {
            app.update();
        }
        let effects = app.world().resource::<CombatEffects>();
        let center = Vec3::new(5.0, 1.0, -5.0);
        let mut starts: Vec<Vec3> = Vec::new();
        for tracer in &effects.tracers {
            if !starts.contains(&tracer.from) {
                starts.push(tracer.from);
            }
            // У машины бойцов нет: линия идёт в её середину.
            assert_eq!(tracer.to, Vec3::new(7.0, 1.0, -5.0));
            assert!(tracer.from.distance(center) < 1.0);
        }
        assert!(starts.len() > 1, "{starts:?}");
        // Каждая вспышка стоит на конце какой-то линии.
        for flash in &effects.flashes {
            assert!(
                effects
                    .tracers
                    .iter()
                    .any(|tracer| tracer.to == flash.position)
            );
        }
    }

    #[test]
    fn last_shot_at_the_dead_draws_a_line_and_a_big_flash() {
        // Двое убивают друг друга в одном тике: после шага в мире никого.
        let mut world = sim::world::World::new(1, Map::new(8, 8));
        let at = Vec2Fixed::from_ints(5, 5);
        let first = world.create_unit(at, UnitKind::Infantry, Side::First);
        let second = world.create_unit(at, UnitKind::Infantry, Side::Second);
        for (id, target) in [(first, second), (second, first)] {
            let unit = world.units.get_mut(id).expect("юнит создан");
            unit.health = 1;
            unit.state = sim::unit::UnitState::Attacking {
                target,
                reason: sim::unit::AttackReason::Ordered,
            };
        }
        world.step();
        assert!(world.units.is_empty());

        let mut app = App::new();
        app.insert_resource(SimWorld { world })
            .init_resource::<CombatEffects>()
            .add_systems(Update, collect);
        app.update();
        let effects = app.world().resource::<CombatEffects>();
        assert_eq!(effects.tracers.len(), 2);
        let radii: Vec<f32> = effects.flashes.iter().map(|flash| flash.radius).collect();
        assert_eq!(
            radii,
            vec![FLASH_RADIUS, DEATH_RADIUS, FLASH_RADIUS, DEATH_RADIUS]
        );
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
            flight: Some(Vec2Fixed::from_ints(1, 0)),
            strike: sim::armor::Strike {
                side: sim::armor::ArmorSide::Front,
                is_pierced: true,
                damage: 1,
            },
        }));
        app.insert_resource(SimWorld { world })
            .init_resource::<CombatEffects>()
            .add_systems(Update, collect);
        app.update();
        app.update();
        assert_eq!(app.world().resource::<CombatEffects>().flashes.len(), 1);
    }

    #[test]
    fn explosion_leaves_a_ring_of_its_radius_for_half_a_second() {
        let mut world = sim::world::World::new(1, Map::new(16, 16));
        world.events.push(WorldEvent::Exploded(Exploded {
            shooter: sim::unit::UnitId {
                index: 0,
                generation: 0,
            },
            position: Vec2Fixed::from_ints(16, 16),
            radius: sim::fixed::Fixed::from_int(5),
        }));
        let mut app = App::new();
        app.insert_resource(SimWorld { world })
            .init_resource::<CombatEffects>()
            .add_systems(Update, collect);
        app.update();
        let effects = app.world().resource::<CombatEffects>();
        assert!(effects.flashes.is_empty());
        assert_eq!(effects.blasts.len(), 1);
        for point in &effects.blasts[0].points {
            let radius = Vec2::new(point.x - 16.0, point.z + 16.0).length();
            assert!((radius - 5.0).abs() < 0.001, "{radius}");
        }

        let mut time = Time::<()>::default();
        time.advance_by(std::time::Duration::from_millis(300));
        app.insert_resource(time).add_systems(Last, age);
        app.update();
        assert_eq!(app.world().resource::<CombatEffects>().blasts.len(), 1);
        app.update();
        assert!(app.world().resource::<CombatEffects>().blasts.is_empty());
    }

    #[test]
    fn blocked_hit_looks_different_from_a_piercing_one() {
        let mut world = sim::world::World::new(1, Map::new(8, 8));
        let at = Vec2Fixed::from_ints(5, 5);
        let id = world.create_unit(at, UnitKind::Vehicle, Side::First);
        let hit = |is_pierced| Hit {
            shooter: id,
            target: id,
            position: at,
            flight: Some(Vec2Fixed::from_ints(1, 0)),
            strike: sim::armor::Strike {
                side: sim::armor::ArmorSide::Front,
                is_pierced,
                damage: 6,
            },
        };
        let pierced = hit_flash(&world, &hit(true));
        let blocked = hit_flash(&world, &hit(false));
        assert_ne!(pierced.color, blocked.color);
        assert!(blocked.radius < pierced.radius);
        assert_eq!(pierced.position, blocked.position);
    }

    #[test]
    fn broken_module_has_its_own_flash_unless_the_unit_is_dead() {
        let mut world = sim::world::World::new(1, Map::new(8, 8));
        let at = Vec2Fixed::from_ints(5, 5);
        let id = world.create_unit(at, UnitKind::Vehicle, Side::First);
        let broken = WorldEvent::ModuleBroken(ModuleBroken {
            unit: id,
            module: sim::modules::Module::Tracks,
        });
        world.events.push(broken);

        let mut app = App::new();
        app.insert_resource(SimWorld { world })
            .init_resource::<CombatEffects>()
            .add_systems(Update, collect);
        app.update();
        let flashes = &app.world().resource::<CombatEffects>().flashes;
        assert_eq!(flashes.len(), 1);
        assert_eq!(flashes[0].position, Vec3::new(5.0, 1.0, -5.0));
        assert_ne!(flashes[0].color, FLASH_COLOR);
        assert_ne!(flashes[0].color, BLOCKED_COLOR);
        assert!(flashes[0].radius > FLASH_RADIUS);

        // Следующий тик: модуль выбит, и машина тут же погибла.
        let mut sim_world = app.world_mut().resource_mut::<SimWorld>();
        sim_world.world.step();
        sim_world.world.units.mark_for_removal(id);
        sim_world.world.units.remove_marked();
        sim_world.world.events.push(broken);
        app.update();
        let flashes = &app.world().resource::<CombatEffects>().flashes;
        assert_eq!(flashes.len(), 1);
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
            color: FLASH_COLOR,
            radius: FLASH_RADIUS,
            lifetime: LIFETIME,
            age: 0.0,
        };
        let tracer = Tracer {
            shooter: UnitId {
                index: 0,
                generation: 0,
            },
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
