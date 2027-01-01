//! Отладочный слой брони: где у машины лоб, борта и корма, откуда в неё
//! попадали и пробило ли. Включается клавишей `B` (`debug_draw.rs`).
//!
//! Сектор это дуга кольца на земле вокруг машины. Цвет каждого куска дуги
//! спрашивается у `sim::armor::side_hit`, своей границы между лбом и бортом
//! здесь нет: изменится правило, изменится и картинка.
//!
//! Отметка попадания это чёрточка снаружи кольца с той стороны, откуда
//! прилетело. Место даёт направление полёта, а не точка касания: снаряд
//! может задеть край круга сбоку, а бронёй его встретит лоб. Навесной снаряд
//! бьёт в крышу, от него крестик над машиной.
//!
//! Отметка хранится как угол от носа. Поэтому она едет и поворачивается
//! вместе с машиной и остаётся у сектора, в который попали. Погибла машина,
//! пропали и её отметки.
//!
//! Попадания собираются и при выключенном слое: его можно включить на паузе,
//! когда бой уже прошёл. Секторы и отметки видны у выделенных, а если никто
//! не выделен, то у всех, как круги в `combat_debug.rs`.

use bevy::prelude::*;
use sim::armor::{Armor, ArmorSide, side_hit};
use sim::event::{Hit, WorldEvent};
use sim::map::Map;
use sim::tick::Tick;
use sim::unit::{Unit, UnitId};
use sim::vec2::Vec2Fixed;
use sim::world::World as SimState;
use std::f32::consts::TAU;

use crate::combat_debug::is_shown;
use crate::combat_view::FlashGizmos;
use crate::debug_draw::{DebugDraw, lifted_point};
use crate::orders::f32_to_fixed;
use crate::selection::Selection;
use crate::simulation::SimWorld;
use crate::unit_pose::heading_yaw;
use crate::unit_view::UnitView;

/// Цвета секторов: чем опаснее попадание, тем тревожнее цвет.
const FRONT_COLOR: Color = Color::srgb(0.2, 0.9, 0.3);
const SIDE_COLOR: Color = Color::srgb(1.0, 0.9, 0.1);
const REAR_COLOR: Color = Color::srgb(1.0, 0.15, 0.1);

/// Цвета отметок те же, что у вспышек в `combat_view.rs`: оранжевый, если
/// броня пробита, голубой, если нет.
const PIERCED_COLOR: Color = Color::srgb(1.0, 0.45, 0.1);
const BLOCKED_COLOR: Color = Color::srgb(0.65, 0.85, 1.0);

/// Радиус кольца секторов, метры. Больше кольца выделения (1,6 м).
const RING_RADIUS: f32 = 2.2;

/// Из скольких отрезков кольцо. Кратно восьми, чтобы граница под 45° от носа
/// приходилась на стык отрезков, а не на середину одного из них.
const RING_PIECES: u32 = 32;

/// Где чёрточка отметки начинается и кончается, метры от середины машины.
const MARK_INNER: f32 = 2.4;
const MARK_OUTER: f32 = 3.6;

/// Крестик попадания в крышу: высота над серединой машины и половина
/// длины его черты, метры.
const ROOF_HEIGHT: f32 = 1.6;
const ROOF_HALF_SIZE: f32 = 0.5;

/// Сколько секунд игрового времени держится отметка: две-три перезарядки
/// пушки, видно несколько последних попаданий.
const MARK_LIFETIME: f32 = 8.0;

/// Место отметки на машине.
#[derive(Clone, Copy, PartialEq, Debug)]
enum MarkPlace {
    /// Прилетело сбоку: угол от носа в радианах, против часовой стрелки,
    /// если смотреть сверху.
    Around { angle: f32 },
    /// Прилетело сверху.
    Roof,
}

/// Отметка одного попадания.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Mark {
    unit: UnitId,
    place: MarkPlace,
    is_pierced: bool,
    age: f32,
}

/// Отметки попаданий, которые ещё не отжили.
#[derive(Resource, Default)]
pub struct ArmorHits {
    marks: Vec<Mark>,
    /// Тик, события которого уже собраны. `FixedUpdate` может сработать
    /// и без шага мира: сценарий, дойдя до конца, стоит на месте.
    collected: Option<Tick>,
}

#[cfg(test)]
impl ArmorHits {
    /// Нет ни отметок, ни памяти о собранном тике. Для теста рестарта.
    pub fn is_empty(&self) -> bool {
        self.marks.is_empty() && self.collected.is_none()
    }
}

/// Есть ли у юнита броня. У пехоты её нет, и показывать нечего.
fn has_armor(world: &SimState, unit: &Unit) -> bool {
    world.game_data.unit_stats(unit.kind).armor != Armor::NONE
}

/// Отметка попадания `hit` в машину `unit`.
fn mark_of(unit: &Unit, hit: &Hit) -> Mark {
    let place = match hit.flight {
        // Прилетело оттуда, куда показывает направление против полёта.
        // Курс после шага тот же, что в момент попадания: системы
        // поворота стоят в `step()` раньше стрельбы.
        Some(flight) => MarkPlace::Around {
            angle: heading_yaw(Vec2Fixed::ZERO - flight) - heading_yaw(unit.heading),
        },
        None => MarkPlace::Roof,
    };
    Mark {
        unit: unit.id,
        place,
        is_pierced: hit.strike.is_pierced,
        age: 0.0,
    }
}

/// Превращает попадания последнего тика в отметки и забывает погибших.
/// Работает в `FixedUpdate` после шага мира.
pub fn collect(sim_world: Res<SimWorld>, mut hits: ResMut<ArmorHits>) {
    let world = &sim_world.world;
    if hits.collected == Some(world.tick) {
        return;
    }
    hits.collected = Some(world.tick);

    hits.marks
        .retain(|mark| world.units.get(mark.unit).is_some());
    for event in &world.events {
        match event {
            WorldEvent::Hit(hit) => {
                // Юнита нет: его убило это же или соседнее попадание,
                // и отметку ставить не на что.
                if let Some(unit) = world.units.get(hit.target)
                    && has_armor(world, unit)
                {
                    hits.marks.push(mark_of(unit, hit));
                }
            }
            WorldEvent::Shot(_)
            | WorldEvent::Exploded(_)
            | WorldEvent::ModuleBroken(_)
            | WorldEvent::Died(_) => {}
        }
    }
}

/// Старит отметки и убирает отжившие. Работает каждый кадр после `draw`.
/// `Res<Time>` в `Update` это игровое время: на паузе оно стоит.
pub fn age(time: Res<Time>, mut hits: ResMut<ArmorHits>) {
    for mark in &mut hits.marks {
        mark.age += time.delta_secs();
    }
    hits.marks.retain(|mark| mark.age < MARK_LIFETIME);
}

/// Цвет сектора, который смотрит под углом `angle` от носа.
fn sector_color(angle: f32) -> Color {
    // Важен только угол между курсом и полётом, поэтому курс берётся
    // простейший, вдоль x, а полёт навстречу взгляду из сектора.
    let heading = Vec2Fixed::from_ints(1, 0);
    let flight = Vec2Fixed::new(f32_to_fixed(-angle.cos()), f32_to_fixed(-angle.sin()));
    match side_hit(heading, flight) {
        ArmorSide::Front => FRONT_COLOR,
        ArmorSide::Side => SIDE_COLOR,
        ArmorSide::Rear => REAR_COLOR,
        ArmorSide::Top => panic!("sector_color: the roof is not a sector"),
    }
}

/// Точка на земле в `distance` метрах от `centre` под углом `angle` от носа
/// машины с курсом `yaw`.
fn point_around(map: &Map, centre: Vec3, yaw: f32, angle: f32, distance: f32) -> Vec3 {
    let direction = yaw + angle;
    // Ось y симуляции это -z Bevy (решение № 31).
    lifted_point(
        map,
        centre.x + distance * direction.cos(),
        centre.z - distance * direction.sin(),
    )
}

/// Отрезок кольца или черта отметки.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Line {
    from: Vec3,
    to: Vec3,
    color: Color,
}

/// Кольцо секторов вокруг машины: отрезки по порядку, начиная от носа.
fn sector_ring(map: &Map, centre: Vec3, yaw: f32) -> Vec<Line> {
    let mut lines = Vec::new();
    for piece in 0..RING_PIECES {
        let start = TAU * piece as f32 / RING_PIECES as f32;
        let end = TAU * (piece + 1) as f32 / RING_PIECES as f32;
        lines.push(Line {
            from: point_around(map, centre, yaw, start, RING_RADIUS),
            to: point_around(map, centre, yaw, end, RING_RADIUS),
            color: sector_color((start + end) / 2.0),
        });
    }
    lines
}

/// Черты одной отметки: одна сбоку или две крестом над крышей.
fn mark_lines(map: &Map, centre: Vec3, yaw: f32, mark: &Mark) -> Vec<Line> {
    let color = if mark.is_pierced {
        PIERCED_COLOR
    } else {
        BLOCKED_COLOR
    };
    match mark.place {
        MarkPlace::Around { angle } => vec![Line {
            from: point_around(map, centre, yaw, angle, MARK_OUTER),
            to: point_around(map, centre, yaw, angle, MARK_INNER),
            color,
        }],
        MarkPlace::Roof => {
            let middle = centre + Vec3::Y * ROOF_HEIGHT;
            let mut lines = Vec::new();
            for ray in [Vec3::new(1.0, 0.0, 1.0), Vec3::new(1.0, 0.0, -1.0)] {
                let ray = ray * ROOF_HALF_SIZE;
                lines.push(Line {
                    from: middle - ray,
                    to: middle + ray,
                    color,
                });
            }
            lines
        }
    }
}

/// Курс нарисованной формы. Форма наклонена по рельефу, поэтому берётся
/// только направление её носа по земле.
fn drawn_yaw(rotation: Quat) -> f32 {
    let nose = rotation * Vec3::X;
    (-nose.z).atan2(nose.x)
}

/// Рисует секторы и отметки, если слой включён. Работает каждый кадр после
/// `unit_view::interpolate`: место и курс берутся у нарисованной формы,
/// чтобы кольцо от неё не отставало.
pub fn draw(
    debug_draw: Res<DebugDraw>,
    selection: Res<Selection>,
    sim_world: Res<SimWorld>,
    hits: Res<ArmorHits>,
    views: Query<(&UnitView, &Transform)>,
    mut ring_lines: Gizmos,
    mut mark_gizmos: Gizmos<FlashGizmos>,
) {
    if !debug_draw.armor {
        return;
    }
    let world = &sim_world.world;
    for (view, transform) in &views {
        if !is_shown(&selection.units, view.id) {
            continue;
        }
        let unit = match world.units.get(view.id) {
            Some(unit) => unit,
            // Формы погибших убирает `unit_shapes::remove_dead` сразу
            // после шага мира.
            None => panic!("armor_debug::draw: {:?} is not in the world", view.id),
        };
        if !has_armor(world, unit) {
            continue;
        }
        let centre = transform.translation;
        let yaw = drawn_yaw(transform.rotation);
        for line in sector_ring(&world.map, centre, yaw) {
            ring_lines.line(line.from, line.to, line.color);
        }
        for mark in &hits.marks {
            if mark.unit != view.id {
                continue;
            }
            for line in mark_lines(&world.map, centre, yaw, mark) {
                mark_gizmos.line(line.from, line.to, line.color);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unit_pose::upright_rotation;
    use sim::armor::Strike;
    use sim::game_data::GameData;
    use sim::unit::{Side, UnitKind};
    use std::f32::consts::{FRAC_PI_2, PI};
    use std::time::Duration;

    fn point(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::from_ints(x, y)
    }

    /// Мир с бронёй и юнит вида `kind` в (20, 20), курс на восток.
    fn world_with(kind: UnitKind) -> (SimState, UnitId) {
        let data = GameData::reference_with_armor();
        let mut world = SimState::with_data(1, Map::new(32, 32), data);
        let id = world.create_unit(point(20, 20), kind, Side::First);
        (world, id)
    }

    fn hit(target: UnitId, flight: Option<Vec2Fixed>, is_pierced: bool) -> Hit {
        Hit {
            shooter: target,
            target,
            position: point(20, 20),
            flight,
            strike: Strike {
                side: ArmorSide::Front,
                is_pierced,
                damage: 6,
            },
        }
    }

    /// Приложение без окна, где события мира уже лежат в `World::events`.
    fn app_with(world: SimState) -> App {
        let mut app = App::new();
        app.insert_resource(SimWorld { world })
            .init_resource::<ArmorHits>()
            .add_systems(Update, collect);
        app
    }

    fn marks(app: &App) -> &Vec<Mark> {
        &app.world().resource::<ArmorHits>().marks
    }

    /// Цвет отрезка кольца, который ближе всех к точке (`x`, `z`) Bevy.
    fn color_near(ring: &[Line], x: f32, z: f32) -> Color {
        let distance = |line: &Line| {
            let middle = (line.from + line.to) / 2.0;
            Vec2::new(middle.x - x, middle.z - z).length()
        };
        ring.iter()
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
            .expect("the ring is not empty")
            .color
    }

    #[test]
    fn sectors_turn_with_the_hull_and_cover_the_whole_ring() {
        let map = Map::new(32, 32);
        let centre = Vec3::new(20.0, 1.0, -20.0);
        for heading in [point(1, 0), point(0, 1), point(-1, 0), point(0, -1)] {
            let ring = sector_ring(&map, centre, heading_yaw(heading));
            let count = |color: Color| ring.iter().filter(|line| line.color == color).count();
            assert_eq!(count(FRONT_COLOR), 8);
            assert_eq!(count(SIDE_COLOR), 16);
            assert_eq!(count(REAR_COLOR), 8);

            // Нос в осях Bevy и направление вбок от него.
            let nose = drawn_yaw(upright_rotation(heading_yaw(heading)));
            let (x, z) = (nose.cos() * 2.0, -nose.sin() * 2.0);
            assert_eq!(color_near(&ring, 20.0 + x, -20.0 + z), FRONT_COLOR);
            assert_eq!(color_near(&ring, 20.0 - x, -20.0 - z), REAR_COLOR);
            assert_eq!(color_near(&ring, 20.0 + z, -20.0 - x), SIDE_COLOR);
            assert_eq!(color_near(&ring, 20.0 - z, -20.0 + x), SIDE_COLOR);
        }
    }

    #[test]
    fn nose_of_the_hull_going_north_is_the_front_sector() {
        // Север это +y симуляции и -z Bevy.
        let ring = sector_ring(&Map::new(32, 32), Vec3::ZERO, heading_yaw(point(0, 1)));
        assert_eq!(color_near(&ring, 0.0, -2.0), FRONT_COLOR);
        assert_eq!(color_near(&ring, 0.0, 2.0), REAR_COLOR);
    }

    #[test]
    fn mark_stands_where_the_shell_came_from_and_turns_with_the_hull() {
        let (world, id) = world_with(UnitKind::Vehicle);
        let unit = world.units.get(id).expect("created");
        // Летит на юг, значит прилетело с севера, в левый борт.
        let mark = mark_of(unit, &hit(id, Some(point(0, -1)), true));
        let centre = Vec3::new(20.0, 1.0, -20.0);

        let lines = mark_lines(&world.map, centre, 0.0, &mark);
        assert_eq!(lines.len(), 1);
        let from = lines[0].from - centre;
        assert!((from.z + MARK_OUTER).abs() < 0.001 && from.x.abs() < 0.001);
        assert!(lines[0].to.distance(centre) < lines[0].from.distance(centre));
        let ring = sector_ring(&world.map, centre, 0.0);
        assert_eq!(color_near(&ring, lines[0].to.x, lines[0].to.z), SIDE_COLOR);

        // Корпус повернулся носом на север: левый борт теперь на западе.
        let turned = mark_lines(&world.map, centre, FRAC_PI_2, &mark)[0].from - centre;
        assert!((turned.x + MARK_OUTER).abs() < 0.001 && turned.z.abs() < 0.001);
    }

    #[test]
    fn mark_counts_the_angle_from_the_heading_at_the_hit() {
        let (mut world, id) = world_with(UnitKind::Vehicle);
        world.units.get_mut(id).expect("created").heading = point(0, 1);
        let unit = world.units.get(id).expect("created");
        // Нос на север, снаряд летит на юг: точно в лоб.
        let mark = mark_of(unit, &hit(id, Some(point(0, -1)), false));
        assert_eq!(mark.place, MarkPlace::Around { angle: 0.0 });
    }

    #[test]
    fn piercing_and_roof_hits_look_different() {
        let (world, id) = world_with(UnitKind::Vehicle);
        let unit = world.units.get(id).expect("created");
        let lines = |flight, is_pierced| {
            let mark = mark_of(unit, &hit(id, flight, is_pierced));
            mark_lines(&world.map, Vec3::ZERO, PI, &mark)
        };
        assert_eq!(lines(Some(point(1, 0)), true)[0].color, PIERCED_COLOR);
        assert_eq!(lines(Some(point(1, 0)), false)[0].color, BLOCKED_COLOR);
        let roof = lines(None, true);
        assert_eq!(roof.len(), 2);
        for line in roof {
            assert_eq!(line.color, PIERCED_COLOR);
            // Крестик выше корпуса, его середина над серединой машины.
            assert_eq!((line.from + line.to) / 2.0, Vec3::Y * ROOF_HEIGHT);
        }
    }

    #[test]
    fn one_tick_is_collected_once_and_the_dead_are_forgotten() {
        let (mut world, id) = world_with(UnitKind::Vehicle);
        let shot = WorldEvent::Hit(hit(id, Some(point(1, 0)), true));
        world.events.push(shot);
        let mut app = app_with(world);
        app.update();
        app.update();
        assert_eq!(marks(&app).len(), 1);

        // Следующий тик: ещё одно попадание, и машина погибла.
        let world = &mut app.world_mut().resource_mut::<SimWorld>().world;
        world.step();
        world.units.mark_for_removal(id);
        world.units.remove_marked();
        world.events.push(shot);
        app.update();
        assert!(marks(&app).is_empty());
    }

    #[test]
    fn infantry_has_no_armor_to_show() {
        for (kind, expected) in [
            (UnitKind::Infantry, false),
            (UnitKind::Vehicle, true),
            (UnitKind::Artillery, true),
        ] {
            let (mut world, id) = world_with(kind);
            assert_eq!(
                has_armor(&world, world.units.get(id).expect("created")),
                expected
            );
            let event = WorldEvent::Hit(hit(id, Some(point(1, 0)), true));
            world.events.push(event);
            let mut app = app_with(world);
            app.update();
            assert_eq!(!marks(&app).is_empty(), expected, "{kind:?}");
        }
    }

    #[test]
    fn mark_lives_eight_seconds_of_game_time() {
        let (mut world, id) = world_with(UnitKind::Vehicle);
        let event = WorldEvent::Hit(hit(id, None, true));
        world.events.push(event);
        let mut app = app_with(world);
        app.init_resource::<Time>().add_systems(Last, age);
        let mut frame = |seconds| {
            let mut time = app.world_mut().resource_mut::<Time>();
            time.advance_by(Duration::from_secs(seconds));
            app.update();
            marks(&app).len()
        };
        // Ноль секунд это пауза: сколько бы кадров ни прошло.
        for (seconds, expected) in [(0, 1), (0, 1), (5, 1), (0, 1), (2, 1), (1, 0)] {
            assert_eq!(frame(seconds), expected);
        }
    }
}
