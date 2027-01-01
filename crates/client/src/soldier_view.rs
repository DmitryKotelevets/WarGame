//! Бойцы отряда на экране: сколько живых, столько фигур.
//!
//! В симуляции отряд это один круг, мест у бойцов нет (`sim::squad`).
//! Расставляет их этот модуль, и это только картинка. Фигуры стоят внутри
//! круга столкновений: поэтому соседние отряды не смешиваются, а клик,
//! который ищет юнит по коробке вокруг круга, находит и крайнего бойца.
//!
//! У отряда есть корневая сущность с `UnitView`, своей формы у неё нет.
//! Бойцы её дочерние. Так выделение, подписи и отладочные слои по-прежнему
//! видят одну сущность на юнит и о бойцах не знают.
//!
//! Корневая сущность поворачивается по курсу, а места бойцов нет: они
//! закреплены по сторонам света, и каждый поворачивается на своём месте.
//! Пехота в симуляции поворачивается мгновенно, и вращайся весь строй, бойцы
//! за тик перелетали бы на другую сторону отряда.
//!
//! Число фигур сверяется с миром после каждого тика (`sync_soldiers`),
//! как и формы юнитов (`unit_shapes`): событий «боец погиб» в `sim` нет.
//! Убирается последний по номеру, остальные с мест не сходят. Тело
//! погибшего пока не остаётся.

use bevy::prelude::*;
use sim::squad::{reload_ticks_of_unit, soldiers_alive};
use sim::unit::{Unit, UnitKind};
use sim::world::World as SimState;
use std::f32::consts::TAU;
use std::ops::Range;

use crate::ground_height::{ground_height, on_ground};
use crate::simulation::SimWorld;
use crate::unit_shapes::{UnitShapes, side_material};
use crate::unit_view::{CUBE_SIZE, UnitView, world_position};

/// Боец: цилиндр такого радиуса и роста, метры.
pub const SOLDIER_RADIUS: f32 = 0.22;
pub const SOLDIER_HEIGHT: f32 = 1.7;

/// Винтовка: тёмный брусок. По ней видно, куда боец смотрит.
pub const RIFLE_LENGTH: f32 = 0.8;
pub const RIFLE_THICKNESS: f32 = 0.1;

/// Высота винтовки над землёй, метры. Столько же у центра формы любого
/// юнита, поэтому трассеры идут на одной высоте.
const RIFLE_HEIGHT: f32 = CUBE_SIZE / 2.0;

/// Насколько центр винтовки впереди центра бойца, метры.
const RIFLE_FORWARD: f32 = 0.35;

/// Сколько бойцов помещается на внешнем кольце. Остальные стоят
/// на внутреннем, их не больше трёх (`sim::squad::MAX_SQUAD` это 12).
const OUTER_RING: u32 = 9;

/// Радиусы колец, метры. Внешнее вместе с телом бойца не выходит за круг
/// юнита, 1 м.
const OUTER_RING_RADIUS: f32 = 0.75;
const INNER_RING_RADIUS: f32 = 0.27;

/// Фигура бойца. В каком он отряде, говорит родительская сущность.
#[derive(Component)]
pub struct SoldierView {
    /// Номер в отряде, с нуля. По нему видно, где он стоит.
    pub number: u32,
}

/// Место бойца `number` в отряде, который целым насчитывает `squad`
/// человек: сдвиг от центра отряда вдоль осей x и z Bevy.
///
/// От числа живых место не зависит: иначе после каждой потери выжившие
/// перебегали бы.
pub fn soldier_place(number: u32, squad: u32) -> Vec2 {
    let outer = squad.min(OUTER_RING);
    if number < outer {
        ring_place(number, outer, OUTER_RING_RADIUS)
    } else {
        ring_place(number - outer, squad - outer, INNER_RING_RADIUS)
    }
}

/// Место `number` из `count` на кольце. Единственному кольцо не нужно:
/// он стоит в центре.
fn ring_place(number: u32, count: u32, radius: f32) -> Vec2 {
    if count == 1 {
        return Vec2::ZERO;
    }
    Vec2::from_angle(TAU * number as f32 / count as f32) * radius
}

/// Сколько бойцов в целом отряде этого юнита. У машин `None`: фигур бойцов
/// у них не бывает. Пехота без отряда (`squad none` в файле) это один
/// человек.
fn full_squad(world: &SimState, kind: UnitKind) -> Option<u32> {
    match kind {
        UnitKind::Infantry => Some(world.game_data.unit_stats(kind).squad.unwrap_or(1)),
        UnitKind::Vehicle | UnitKind::Artillery => None,
    }
}

/// Сколько фигур бойцов у юнита сейчас. У машин ноль.
pub fn soldier_count(world: &SimState, unit: &Unit) -> u32 {
    match full_squad(world, unit.kind) {
        Some(_) => {
            let stats = world.game_data.unit_stats(unit.kind);
            soldiers_alive(stats, unit.health).unwrap_or(1)
        }
        None => 0,
    }
}

/// Винтовка бойца, чья очередь `turn`: отсюда вылетает пуля, сюда же
/// попадает чужая. `None`: у юнита бойцов нет.
pub fn soldier_point(world: &SimState, unit: &Unit, turn: u32) -> Option<Vec3> {
    let squad = full_squad(world, unit.kind)?;
    let alive = soldier_count(world, unit);
    if alive == 0 {
        return None;
    }
    let place = soldier_place(turn % alive, squad);
    let centre = world_position(unit.position);
    let feet = on_ground(&world.map, centre + Vec3::new(place.x, 0.0, place.y));
    Some(feet + Vec3::Y * RIFLE_HEIGHT)
}

/// Который по счёту выстрел юнит делает в этом тике, если стреляет
/// не переставая. По этому числу бойцы стреляют по очереди.
///
/// Между выстрелами проходит ровно перезарядка, поэтому от выстрела
/// к выстрелу число растёт на единицу. Остаток от деления самого тика
/// не подошёл бы: при четырёх живых и восьми тиках стрелял бы всё время
/// один и тот же.
pub fn shot_turn(world: &SimState, unit: &Unit) -> u32 {
    // Ноль у безоружного: он не стреляет, а делить на ноль нельзя.
    let reload = reload_ticks_of_unit(&world.game_data, unit).max(1);
    world.tick.raw() / reload
}

/// Добавляет отряду `parent` фигуры с номерами `numbers`. По местам их
/// ставит `place_soldiers` в этом же кадре.
pub fn add_soldiers(
    commands: &mut Commands,
    shapes: &UnitShapes,
    parent: Entity,
    unit: &Unit,
    numbers: Range<u32>,
) {
    for number in numbers {
        commands.entity(parent).with_child((
            SoldierView { number },
            Mesh3d(shapes.soldier_mesh.clone()),
            MeshMaterial3d(side_material(shapes, unit.side)),
            children![(
                Mesh3d(shapes.rifle_mesh.clone()),
                MeshMaterial3d(shapes.nose_material.clone()),
                Transform::from_xyz(RIFLE_FORWARD, RIFLE_HEIGHT - SOLDIER_HEIGHT / 2.0, 0.0),
            )],
        ));
    }
}

/// Сверяет число фигур с числом живых. Работает в `FixedUpdate` после
/// `unit_shapes::add_new_units`.
pub fn sync_soldiers(
    mut commands: Commands,
    sim_world: Res<SimWorld>,
    shapes: Res<UnitShapes>,
    squads: Query<(Entity, &UnitView, Option<&Children>)>,
    soldiers: Query<&SoldierView>,
) {
    for (entity, view, children) in &squads {
        let unit = match sim_world.world.units.get(view.id) {
            Some(unit) => unit,
            // Формы погибших убрал `unit_shapes::remove_dead`.
            None => panic!("sync_soldiers: unit {:?} is gone", view.id),
        };
        let wanted = soldier_count(&sim_world.world, unit);
        // Номера идут подряд с нуля, поэтому сколько их, столько и занято.
        let mut shown = 0;
        // Детей нет у отряда, которому фигур ещё не дали.
        for child in children.into_iter().flatten() {
            let Ok(soldier) = soldiers.get(*child) else {
                // «Нос» или башня машины.
                continue;
            };
            shown += 1;
            if soldier.number >= wanted {
                // Винтовка уходит вместе с бойцом.
                commands.entity(*child).despawn();
            }
        }
        add_soldiers(&mut commands, &shapes, entity, unit, shown..wanted);
    }
}

/// Каждый кадр ставит бойцов по местам. Работает после
/// `unit_view::interpolate`: отряд уже стоит там, где он нарисован
/// в этом кадре.
pub fn place_soldiers(
    sim_world: Res<SimWorld>,
    squads: Query<&Transform, (With<UnitView>, Without<SoldierView>)>,
    mut soldiers: Query<(&SoldierView, &ChildOf, &mut Transform)>,
) {
    let world = &sim_world.world;
    let Some(squad) = full_squad(world, UnitKind::Infantry) else {
        panic!("place_soldiers: infantry always has soldiers");
    };
    for (soldier, parent, mut transform) in &mut soldiers {
        let centre = match squads.get(parent.parent()) {
            Ok(centre) => centre,
            Err(error) => panic!("place_soldiers: a soldier without a squad: {error}"),
        };
        let place = soldier_place(soldier.number, squad);
        let (x, z) = (
            centre.translation.x + place.x,
            centre.translation.z + place.y,
        );
        // Высота земли берётся под самим бойцом: на склоне у каждого своя.
        let y = ground_height(&world.map, x, z) + SOLDIER_HEIGHT / 2.0;
        let shift = Vec3::new(x, y, z) - centre.translation;
        // Сдвиг дочерней сущности Bevy повернёт вместе с отрядом. Обратный
        // поворот заранее оставляет место там, где оно было. Сам боец
        // поворачивается с отрядом: своего поворота у него нет.
        transform.translation = centre.rotation.inverse() * shift;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::advance;
    use crate::unit_shapes::{add_new_units, remove_dead};
    use crate::unit_view::{interpolate, record_positions, setup};
    use bevy::time::TimeUpdateStrategy;
    use sim::command::Command;
    use sim::fixed::Fixed as SimFixed;
    use sim::game_data::GameData;
    use sim::map::{CellCoord, Map};
    use sim::squad::MAX_SQUAD;
    use sim::unit::{Side, UnitId};
    use sim::vec2::Vec2Fixed;
    use std::collections::BTreeMap;
    use std::time::Duration;

    const TICK: Duration = Duration::from_millis(40);

    /// Мир с отрядами по пять и бронёй.
    fn squad_world(map: Map) -> SimState {
        let mut data = GameData::reference_with_armor();
        data.use_squads();
        SimState::with_data(1, map, data)
    }

    /// Приложение без окна с теми же системами, что в `main.rs`. Кадр это
    /// один тик.
    fn test_app(world: SimState) -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, TransformPlugin))
            .insert_resource(Time::<Fixed>::from_duration(TICK))
            .insert_resource(TimeUpdateStrategy::ManualDuration(TICK))
            .insert_resource(SimWorld { world })
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .add_systems(Startup, setup)
            .add_systems(
                FixedUpdate,
                (
                    advance,
                    remove_dead,
                    add_new_units,
                    sync_soldiers,
                    record_positions,
                )
                    .chain(),
            )
            .add_systems(Update, (interpolate, place_soldiers).chain());
        app.update();
        app
    }

    /// Где стоит и куда смотрит каждый боец отряда, по номерам.
    fn soldiers(app: &mut App, id: UnitId) -> BTreeMap<u32, (Vec3, Vec3)> {
        let mut squads = app.world_mut().query::<&UnitView>();
        let mut query = app
            .world_mut()
            .query::<(&SoldierView, &ChildOf, &GlobalTransform)>();
        let mut found = BTreeMap::new();
        for (soldier, parent, transform) in query.iter(app.world()) {
            let squad = squads
                .get(app.world(), parent.parent())
                .expect("отряд есть");
            if squad.id == id {
                let front = transform.rotation() * Vec3::X;
                let old = found.insert(soldier.number, (transform.translation(), front));
                assert!(old.is_none(), "номер {} встретился дважды", soldier.number);
            }
        }
        found
    }

    fn numbers(app: &mut App, id: UnitId) -> Vec<u32> {
        soldiers(app, id).into_keys().collect()
    }

    fn set_health(app: &mut App, id: UnitId, health: u32) {
        let mut sim_world = app.world_mut().resource_mut::<SimWorld>();
        sim_world.world.units.get_mut(id).expect("жив").health = health;
    }

    fn add(world: &mut SimState, x: i32, y: i32, kind: UnitKind, side: Side) -> UnitId {
        world.create_unit(Vec2Fixed::from_ints(x, y), kind, side)
    }

    #[test]
    fn soldiers_fit_the_circle_and_do_not_touch() {
        for squad in 1..=MAX_SQUAD {
            let places: Vec<Vec2> = (0..squad).map(|n| soldier_place(n, squad)).collect();
            for (number, place) in places.iter().enumerate() {
                assert!(
                    place.length() + SOLDIER_RADIUS <= 1.0,
                    "{number} из {squad}: {place}"
                );
                for other in &places[..number] {
                    assert!(
                        place.distance(*other) >= 2.0 * SOLDIER_RADIUS,
                        "{number} из {squad}: {place} и {other}"
                    );
                }
            }
        }
        assert_eq!(soldier_place(0, 1), Vec2::ZERO);
        // Коробка выделения выше бойца.
        const { assert!(SOLDIER_HEIGHT <= CUBE_SIZE) };
    }

    #[test]
    fn there_are_as_many_figures_as_living_soldiers() {
        let mut world = squad_world(Map::new(16, 16));
        let squad = add(&mut world, 10, 10, UnitKind::Infantry, Side::First);
        let tank = add(&mut world, 20, 20, UnitKind::Vehicle, Side::First);
        let mut app = test_app(world);
        let before = soldiers(&mut app, squad);
        assert_eq!(before.len(), 5);
        assert!(soldiers(&mut app, tank).is_empty());

        // 81: трое живых. Они остались на своих местах.
        set_health(&mut app, squad, 81);
        app.update();
        let after = soldiers(&mut app, squad);
        assert_eq!(after.keys().copied().collect::<Vec<u32>>(), vec![0, 1, 2]);
        for (number, place) in &after {
            assert_eq!(place, &before[number]);
        }

        // Отряд погиб: нет ни фигур, ни винтовок. От танка остаются корпус,
        // «нос», башня и ствол.
        let mut sim_world = app.world_mut().resource_mut::<SimWorld>();
        sim::damage::apply_damage(&mut sim_world.world, squad, 1000);
        app.update();
        assert!(soldiers(&mut app, squad).is_empty());
        let mut meshes = app.world_mut().query::<&Mesh3d>();
        assert_eq!(meshes.iter(app.world()).count(), 4);
    }

    #[test]
    fn new_squad_size_from_the_file_changes_the_figures() {
        let mut world = squad_world(Map::new(16, 16));
        let squad = add(&mut world, 10, 10, UnitKind::Infantry, Side::First);
        let mut app = test_app(world);
        // Потом `none`: отряда нет, но пехотинец на экране остаётся.
        for (size, figures) in [(Some(4), 4), (Some(10), 10), (Some(5), 5), (None, 1)] {
            let mut sim_world = app.world_mut().resource_mut::<SimWorld>();
            let mut data = sim_world.world.game_data.clone();
            data.infantry.squad = size;
            let tick = sim_world.world.tick;
            sim_world
                .world
                .schedule_command(tick, Command::SetGameData(Box::new(data)));
            app.update();
            let expected: Vec<u32> = (0..figures).collect();
            assert_eq!(numbers(&mut app, squad), expected, "{size:?}");
        }
    }

    #[test]
    fn turning_squad_keeps_the_places_and_every_soldier_turns() {
        let mut world = squad_world(Map::new(16, 16));
        let squad = add(&mut world, 10, 10, UnitKind::Infantry, Side::First);
        let mut app = test_app(world);
        let before = soldiers(&mut app, squad);

        let mut sim_world = app.world_mut().resource_mut::<SimWorld>();
        let unit = sim_world.world.units.get_mut(squad).expect("жив");
        unit.heading = Vec2Fixed::from_ints(0, 1);
        unit.aim = unit.heading;
        // Два кадра: форма показывает мир с опозданием на тик.
        app.update();
        app.update();
        let after = soldiers(&mut app, squad);
        assert_eq!(after.len(), 5);
        for (number, (place, front)) in &after {
            let (old_place, old_front) = before[number];
            assert!(place.distance(old_place) < 1e-4, "{number}: {place}");
            assert!(old_front.distance(Vec3::X) < 1e-4);
            // Север симуляции это -Z Bevy.
            assert!(front.distance(Vec3::NEG_Z) < 1e-4, "{number}: {front}");
        }
    }

    #[test]
    fn everyone_stands_on_the_ground_of_a_slope() {
        // Склон поднимается на восток.
        let mut map = Map::new(8, 8);
        for x in 0..8 {
            for y in 0..8 {
                let column = i32::try_from(x).expect("столбец помещается в i32");
                map.set_elevation(CellCoord { x, y }, SimFixed::from_int(column));
            }
        }
        let mut world = squad_world(map.clone());
        let squad = add(&mut world, 8, 8, UnitKind::Infantry, Side::First);
        let mut app = test_app(world);
        let mut heights = Vec::new();
        for (place, _) in soldiers(&mut app, squad).into_values() {
            let feet = place.y - SOLDIER_HEIGHT / 2.0;
            let ground = ground_height(&map, place.x, place.z);
            assert!((feet - ground).abs() < 1e-3, "ноги {feet}, земля {ground}");
            heights.push(ground);
        }
        heights.sort_by(f32::total_cmp);
        assert_eq!(heights.len(), 5);
        assert!(heights[4] - heights[0] > 0.3, "на склоне: {heights:?}");
    }

    #[test]
    fn soldiers_have_the_colour_of_their_side() {
        let mut world = squad_world(Map::new(16, 16));
        let own = add(&mut world, 4, 4, UnitKind::Infantry, Side::First);
        let enemy = add(&mut world, 28, 28, UnitKind::Infantry, Side::Second);
        let mut app = test_app(world);
        let shapes = app.world().resource::<UnitShapes>();
        let materials = [shapes.material.clone(), shapes.enemy_material.clone()];
        let mut squads = app.world_mut().query::<&UnitView>();
        let mut query = app
            .world_mut()
            .query_filtered::<(&ChildOf, &MeshMaterial3d<StandardMaterial>), With<SoldierView>>();
        let mut counts = [0, 0];
        for (parent, material) in query.iter(app.world()) {
            let squad = squads
                .get(app.world(), parent.parent())
                .expect("отряд есть");
            for (place, id) in [own, enemy].into_iter().enumerate() {
                if squad.id == id {
                    assert_eq!(material.0, materials[place]);
                    counts[place] += 1;
                }
            }
        }
        assert_eq!(counts, [5, 5]);
    }

    #[test]
    fn all_the_living_shoot_in_turn() {
        for alive in 1..=5 {
            let mut world = squad_world(Map::new(32, 32));
            let squad = add(&mut world, 20, 20, UnitKind::Infantry, Side::First);
            let target = add(&mut world, 40, 20, UnitKind::Infantry, Side::Second);
            world.units.get_mut(squad).expect("жив").health = alive * 40;
            let silent = world.units.get_mut(target).expect("жив");
            silent.stance = sim::stance::Stance::HoldFire;
            world.schedule_command(
                world.tick,
                Command::Attack {
                    units: vec![squad],
                    target,
                },
            );
            let mut shooters = Vec::new();
            while shooters.len() < 5 {
                world.step();
                let unit = world.units.get(squad).expect("в него не стреляют");
                let has_shot = world
                    .events
                    .iter()
                    .any(|event| matches!(event, sim::event::WorldEvent::Shot(_)));
                if has_shot {
                    shooters.push(shot_turn(&world, unit) % alive);
                }
            }
            shooters.truncate(usize::try_from(alive).expect("мало"));
            shooters.sort();
            assert_eq!(shooters, (0..alive).collect::<Vec<u32>>(), "{alive}");
        }
    }

    #[test]
    fn bullets_start_at_a_rifle_of_a_living_soldier() {
        let mut world = squad_world(Map::new(16, 16));
        let squad = add(&mut world, 10, 10, UnitKind::Infantry, Side::First);
        let tank = add(&mut world, 20, 20, UnitKind::Vehicle, Side::First);
        world.units.get_mut(squad).expect("жив").health = 80;
        let unit = world.units.get(squad).expect("жив");
        for turn in 0..4 {
            let place = soldier_place(turn % 2, 5);
            assert_eq!(
                soldier_point(&world, unit, turn),
                Some(Vec3::new(10.0 + place.x, 1.0, -10.0 + place.y))
            );
        }
        let tank = world.units.get(tank).expect("жив");
        assert_eq!(soldier_point(&world, tank, 0), None);
    }
}
