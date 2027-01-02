//! Тесты перехода в укрытие: кто ищет, какое место выбирает, как доходит.
//!
//! В модуле только тесты, в программу он не попадает.
//!
//! Почти все тесты идут на одной карте 64 на 64 м. Поперёк неё стоит
//! стенка: клетки x от 5 до 15, y = 10, в метрах y от 20 до 22. Отряд
//! приезжает снизу в точку (21, 15), враг сверху. Клетка вплотную
//! к стенке под ним имеет центр (21, 19), до неё 4 м.

use crate::command::Command;
use crate::cover::{Cover, unit_cover};
use crate::event::WorldEvent;
use crate::fixed::Fixed;
use crate::map::{CellCoord, CellObject, Map};
use crate::stance::Stance;
use crate::test_maps::{disable_chase, make_tough};
use crate::tick::Tick;
use crate::unit::{AttackReason, Side, Unit, UnitId, UnitKind, UnitState};
use crate::vec2::Vec2Fixed;
use crate::world::World;
use proptest::prelude::*;

fn point(x: i32, y: i32) -> Vec2Fixed {
    Vec2Fixed::from_ints(x, y)
}

fn cell(x: u32, y: u32) -> CellCoord {
    CellCoord { x, y }
}

/// Карта из начала файла; `put` ставит в клетку то, из чего сделана стенка.
fn map_with_wall(put: fn(&mut Map, CellCoord)) -> Map {
    let mut map = Map::new(32, 32);
    for x in 5..16 {
        put(&mut map, cell(x, 10));
    }
    map
}

fn low_wall(map: &mut Map, place: CellCoord) {
    map.set_object(place, CellObject::LowWall);
}

fn high_wall(map: &mut Map, place: CellCoord) {
    map.set_passable(place, false);
}

fn bushes(map: &mut Map, place: CellCoord) {
    map.set_object(place, CellObject::Bushes);
}

/// Мир, где никто не погибнет и не погонится за врагом.
fn world_on(map: Map) -> World {
    let mut world = World::new(1, map);
    world.game_data.use_squads();
    make_tough(&mut world);
    disable_chase(&mut world);
    world
}

fn squad(world: &mut World, position: Vec2Fixed) -> UnitId {
    world.create_unit(position, UnitKind::Infantry, Side::First)
}

/// Враг, который стоит и молчит: стрельба этим тестам не нужна.
fn silent_enemy(world: &mut World, position: Vec2Fixed) -> UnitId {
    let enemy = world.create_unit(position, UnitKind::Infantry, Side::Second);
    set_stance(world, enemy, Stance::HoldFire);
    enemy
}

fn set_stance(world: &mut World, unit: UnitId, stance: Stance) {
    world.units.get_mut(unit).expect("жив").stance = stance;
}

fn order_move(world: &mut World, unit: UnitId, target: Vec2Fixed) {
    world.schedule_command(world.tick, Command::MoveTo { unit, target });
}

fn steps(world: &mut World, count: u32) {
    for _ in 0..count {
        world.step();
    }
}

fn unit(world: &World, id: UnitId) -> &Unit {
    world.units.get(id).expect("жив")
}

fn is_taking_cover(world: &World, id: UnitId) -> bool {
    matches!(unit(world, id).state, UnitState::TakingCover { .. })
}

/// Шаги до тика, в котором отряд пошёл к укрытию.
fn steps_until_taking_cover(world: &mut World, id: UnitId) {
    for _ in 0..300 {
        world.step();
        if is_taking_cover(world, id) {
            return;
        }
    }
    panic!("отряд так и не пошёл к укрытию");
}

/// Где встал отряд, которому приказали ехать в `target`.
fn place_after_move(world: &mut World, id: UnitId, target: Vec2Fixed) -> Vec2Fixed {
    order_move(world, id, target);
    steps(world, 300);
    unit(world, id).position
}

// --- Кто ищет ---

#[test]
fn squad_goes_to_the_wall_and_its_post_is_there() {
    let mut world = world_on(map_with_wall(low_wall));
    let id = squad(&mut world, point(21, 5));
    set_stance(&mut world, id, Stance::HoldFire);
    silent_enemy(&mut world, point(21, 45));
    assert_eq!(
        place_after_move(&mut world, id, point(21, 15)),
        point(21, 19)
    );
    let post = point(21, 19);
    assert_eq!(unit(&world, id).state, UnitState::Standing { post });
    let from_the_enemy = point(0, -1);
    assert_eq!(
        unit_cover(&world, unit(&world, id), from_the_enemy),
        Cover::Heavy
    );
}

#[test]
fn squad_stays_without_a_reason_to_hide() {
    let target = point(21, 15);
    // Нет ни врага, ни курса.
    let mut world = world_on(map_with_wall(low_wall));
    let id = squad(&mut world, point(21, 5));
    assert_eq!(place_after_move(&mut world, id, target), target);

    // Держит позицию.
    let mut world = world_on(map_with_wall(low_wall));
    let id = squad(&mut world, point(21, 5));
    set_stance(&mut world, id, Stance::HoldPosition);
    silent_enemy(&mut world, point(21, 45));
    assert_eq!(place_after_move(&mut world, id, target), target);

    // Машина.
    let mut world = world_on(map_with_wall(low_wall));
    let id = world.create_unit(point(21, 5), UnitKind::Vehicle, Side::First);
    silent_enemy(&mut world, point(21, 45));
    assert_eq!(place_after_move(&mut world, id, target), target);
}

#[test]
fn cover_is_taken_up_to_six_metres_away() {
    // До центра (21, 19) ровно 6 м, потом на метр дальше.
    for (target, place) in [
        (point(21, 13), point(21, 19)),
        (point(21, 12), point(21, 12)),
    ] {
        let mut world = world_on(map_with_wall(low_wall));
        let id = squad(&mut world, point(21, 3));
        silent_enemy(&mut world, point(21, 52));
        assert_eq!(place_after_move(&mut world, id, target), place);
    }
}

#[test]
fn every_way_to_come_by_order_counts() {
    for what in 0..3 {
        let mut world = world_on(map_with_wall(low_wall));
        let id = squad(&mut world, point(21, 5));
        silent_enemy(&mut world, point(21, 60));
        let target = point(21, 15);
        let units = vec![id];
        let command = match what {
            0 => Command::MoveTo { unit: id, target },
            1 => Command::MoveGroup { units, target },
            _ => Command::AttackMove { units, target },
        };
        world.schedule_command(world.tick, command);
        steps(&mut world, 300);
        assert_eq!(
            unit(&world, id).position,
            point(21, 19),
            "вид приказа {what}"
        );
    }
}

#[test]
fn return_to_the_post_does_not_look_for_cover() {
    let mut world = world_on(map_with_wall(low_wall));
    let post = point(21, 15);
    let id = squad(&mut world, post);
    silent_enemy(&mut world, point(21, 52));
    // Столкнули на 3 м.
    world.units.get_mut(id).expect("жив").position = point(18, 15);
    steps(&mut world, 300);
    assert_eq!(unit(&world, id).position, post);
}

#[test]
fn finished_attack_does_not_look_for_cover() {
    let mut world = world_on(map_with_wall(low_wall));
    let id = squad(&mut world, point(21, 3));
    silent_enemy(&mut world, point(21, 62));
    // Цель погибнет, когда отряд по дороге к ней огибает левый конец
    // стенки: до клетки под ним, с центром (11, 19), близко.
    let target = silent_enemy(&mut world, point(21, 44));
    let units = vec![id];
    world.schedule_command(world.tick, Command::Attack { units, target });
    steps(&mut world, 120);
    let place = unit(&world, id).position;
    assert!(
        (point(11, 19) - place).length() <= Fixed::from_int(4),
        "{place:?}"
    );
    world.units.mark_for_removal(target);
    steps(&mut world, 200);
    assert_eq!(unit(&world, id).position, place);
}

#[test]
fn squad_pushed_out_of_cover_comes_back() {
    let mut world = world_on(map_with_wall(low_wall));
    let id = squad(&mut world, point(21, 5));
    silent_enemy(&mut world, point(21, 55));
    place_after_move(&mut world, id, point(21, 15));
    world.units.get_mut(id).expect("жив").position = point(21, 16);
    steps(&mut world, 100);
    assert_eq!(unit(&world, id).position, point(21, 19));
}

// --- Какое место ---

#[test]
fn ordered_facing_is_stronger_than_the_nearest_enemy() {
    // Стенка защищает сверху. Враг снизу, а велено смотреть вверх.
    for (direction, place) in [
        (Some(point(0, 1)), point(21, 19)),
        (None, point(21, 15)),
        (Some(point(1, 0)), point(21, 15)),
    ] {
        let mut world = world_on(map_with_wall(low_wall));
        let id = squad(&mut world, point(35, 15));
        silent_enemy(&mut world, point(21, 1));
        set_stance(&mut world, id, Stance::HoldFire);
        let target = point(21, 15);
        order_move(&mut world, id, target);
        if let Some(direction) = direction {
            let units = vec![id];
            world.schedule_command(world.tick, Command::Face { units, direction });
        }
        steps(&mut world, 300);
        assert_eq!(unit(&world, id).position, place, "{direction:?}");
        // Курс пережил переход.
        assert_eq!(unit(&world, id).facing, direction);
    }
}

#[test]
fn heavy_cover_wins_over_a_nearer_light_one() {
    let mut map = map_with_wall(low_wall);
    bushes(&mut map, cell(11, 7));
    let mut world = world_on(map);
    let id = squad(&mut world, point(21, 5));
    silent_enemy(&mut world, point(21, 52));
    assert_eq!(
        place_after_move(&mut world, id, point(21, 15)),
        point(21, 19)
    );
}

#[test]
fn bushes_are_taken_when_there_is_nothing_better() {
    let mut map = Map::new(32, 32);
    bushes(&mut map, cell(11, 8));
    bushes(&mut map, cell(12, 9));
    let mut world = world_on(map);
    let id = squad(&mut world, point(21, 5));
    silent_enemy(&mut world, point(21, 52));
    // Ближние из двух.
    assert_eq!(
        place_after_move(&mut world, id, point(21, 15)),
        point(23, 17)
    );
}

#[test]
fn nearest_enemy_decides_the_side() {
    // Клетка между двумя стенками: одна сверху, другая справа внизу.
    for (near, far, place) in [
        (point(21, 40), point(61, 15), point(21, 19)),
        (point(45, 15), point(21, 62), point(25, 15)),
    ] {
        let mut map = map_with_wall(low_wall);
        low_wall(&mut map, cell(13, 7));
        let mut world = world_on(map);
        let id = squad(&mut world, point(21, 5));
        set_stance(&mut world, id, Stance::HoldFire);
        silent_enemy(&mut world, far);
        silent_enemy(&mut world, near);
        assert_eq!(place_after_move(&mut world, id, point(21, 15)), place);
    }
}

#[test]
fn squad_already_in_cover_stays() {
    // В кустах, а стенка в двух метрах.
    let mut map = map_with_wall(low_wall);
    bushes(&mut map, cell(10, 8));
    let mut world = world_on(map);
    let id = squad(&mut world, point(21, 5));
    silent_enemy(&mut world, point(21, 52));
    let target = point(21, 17);
    assert_eq!(place_after_move(&mut world, id, target), target);

    // За серединой высокой стены: к углу не выбегает, хотя он в 4 м.
    let mut world = world_on(map_with_wall(high_wall));
    let id = squad(&mut world, point(27, 5));
    silent_enemy(&mut world, point(50, 44));
    let target = point(27, 19);
    assert_eq!(place_after_move(&mut world, id, target), target);
}

#[test]
fn cover_without_a_shot_is_useless() {
    // Враг прямо за высокой стеной: укрытия под ней есть, но стрелять
    // из них некуда.
    let target = point(21, 15);
    let mut world = world_on(map_with_wall(high_wall));
    let id = squad(&mut world, point(21, 5));
    silent_enemy(&mut world, point(21, 52));
    assert_eq!(place_after_move(&mut world, id, target), target);

    // Враг наискосок, примерно в 55° от направления на стену: крайняя
    // клетка (31, 19) прикрыта и видит его мимо угла.
    let mut world = world_on(map_with_wall(high_wall));
    let id = squad(&mut world, point(29, 5));
    silent_enemy(&mut world, point(59, 39));
    assert_eq!(
        place_after_move(&mut world, id, point(29, 15)),
        point(31, 19)
    );
}

#[test]
fn line_to_a_very_near_enemy_ends_at_him() {
    // Враг в 5 м от укрытия, сразу за высокой стеной: его не видно.
    let target = point(21, 15);
    let mut world = world_on(map_with_wall(high_wall));
    let id = squad(&mut world, point(21, 5));
    silent_enemy(&mut world, point(21, 24));
    assert_eq!(place_after_move(&mut world, id, target), target);

    // Враг за низкой стенкой, а высокая стоит у него за спиной и не мешает.
    let mut map = map_with_wall(low_wall);
    for x in 5..16 {
        high_wall(&mut map, cell(x, 12));
    }
    let mut world = world_on(map);
    let id = squad(&mut world, point(21, 5));
    silent_enemy(&mut world, point(21, 23));
    assert_eq!(place_after_move(&mut world, id, target), point(21, 19));
}

#[test]
fn squad_does_not_go_around_the_wall() {
    // Приехал с вражеской стороны стенки: укрытие за ней, в 6 м.
    let mut world = world_on(map_with_wall(low_wall));
    let id = squad(&mut world, point(21, 35));
    set_stance(&mut world, id, Stance::HoldFire);
    silent_enemy(&mut world, point(21, 60));
    let target = point(21, 24);
    assert_eq!(place_after_move(&mut world, id, target), target);
}

// --- Как доходит ---

#[test]
fn squad_reaches_the_cover_before_it_shoots() {
    let mut world = world_on(map_with_wall(low_wall));
    let id = squad(&mut world, point(21, 5));
    // До врага 28 м от точки приказа: он на дальности винтовки всё время
    // перехода.
    let enemy = silent_enemy(&mut world, point(21, 43));
    order_move(&mut world, id, point(21, 15));
    steps_until_taking_cover(&mut world, id);
    let mut shots = 0;
    for _ in 0..60 {
        world.step();
        for event in &world.events {
            if let WorldEvent::Shot(shot) = event
                && shot.shooter == id
            {
                shots += 1;
                assert_eq!(unit(&world, id).position, point(21, 19));
            }
        }
    }
    assert!(shots > 0);
    let post = point(21, 19);
    let reason = AttackReason::OnGuard { post };
    let target = enemy;
    assert_eq!(
        unit(&world, id).state,
        UnitState::Attacking { target, reason }
    );
}

#[test]
fn new_order_cancels_the_way_to_cover() {
    let mut world = world_on(map_with_wall(low_wall));
    let id = squad(&mut world, point(21, 5));
    silent_enemy(&mut world, point(21, 60));
    order_move(&mut world, id, point(21, 15));
    steps_until_taking_cover(&mut world, id);
    let target = point(45, 7);
    assert_eq!(place_after_move(&mut world, id, target), target);
}

#[test]
fn hold_position_stops_the_squad_on_its_way() {
    let mut world = world_on(map_with_wall(low_wall));
    let id = squad(&mut world, point(21, 5));
    silent_enemy(&mut world, point(21, 60));
    order_move(&mut world, id, point(21, 15));
    steps_until_taking_cover(&mut world, id);
    let units = vec![id];
    let stance = Stance::HoldPosition;
    world.schedule_command(world.tick, Command::SetStance { units, stance });
    world.step();
    let post = unit(&world, id).position;
    assert!(post != point(21, 19));
    steps(&mut world, 100);
    assert_eq!(unit(&world, id).state, UnitState::Standing { post });
}

#[test]
fn group_shares_the_wall() {
    let mut world = world_on(map_with_wall(low_wall));
    let mut ids = Vec::new();
    for number in 0..5 {
        ids.push(squad(&mut world, point(13 + 4 * number, 5)));
    }
    silent_enemy(&mut world, point(21, 62));
    let units = ids.clone();
    // Строй крестом, до стенки от заднего места 4,5 м, а переднее уже
    // вплотную к ней.
    let target = point(21, 17);
    world.schedule_command(world.tick, Command::MoveGroup { units, target });
    steps(&mut world, 600);
    let from_the_enemy = point(0, -1);
    for (number, id) in ids.iter().enumerate() {
        let state = unit(&world, *id).state;
        assert!(matches!(state, UnitState::Standing { .. }), "{state:?}");
        let cover = unit_cover(&world, unit(&world, *id), from_the_enemy);
        assert_eq!(cover, Cover::Heavy, "отряд {number}");
        for other in &ids[number + 1..] {
            let gap = (unit(&world, *id).position - unit(&world, *other).position).length();
            assert!(gap >= Fixed::from_ratio(19, 10), "{gap:?}");
        }
    }
}

#[test]
fn squad_leaves_its_group_when_it_goes_to_cover() {
    // Иначе сосед, который ещё едет, обменялся бы с ним местами.
    let mut world = world_on(map_with_wall(low_wall));
    let id = squad(&mut world, point(21, 5));
    let other = squad(&mut world, point(61, 5));
    silent_enemy(&mut world, point(21, 62));
    let units = vec![id, other];
    let target = point(21, 15);
    world.schedule_command(world.tick, Command::MoveGroup { units, target });
    steps_until_taking_cover(&mut world, id);
    assert_eq!(unit(&world, id).group_order, None);
    assert!(unit(&world, other).group_order.is_some());
}

#[test]
fn taken_places_are_skipped() {
    // Ближнее место занято своим, чужим, свой только едет туда, или
    // оно пост того, кто сейчас стреляет в стороне.
    for who in 0..4 {
        let mut world = world_on(map_with_wall(low_wall));
        let id = squad(&mut world, point(21, 5));
        silent_enemy(&mut world, point(21, 60));
        let place = point(21, 19);
        match who {
            0 => {
                let friend = squad(&mut world, place);
                set_stance(&mut world, friend, Stance::HoldFire);
            }
            1 => {
                silent_enemy(&mut world, place);
                // Ближайший враг теперь рядом, поэтому сторону задаёт курс.
            }
            2 => {
                let friend = squad(&mut world, point(61, 19));
                order_move(&mut world, friend, place);
            }
            _ => {
                let friend = squad(&mut world, point(51, 15));
                let target = silent_enemy(&mut world, point(51, 40));
                let reason = AttackReason::OnGuard { post: place };
                let state = UnitState::Attacking { target, reason };
                world.units.get_mut(friend).expect("жив").state = state;
            }
        }
        order_move(&mut world, id, point(21, 15));
        let units = vec![id];
        let direction = point(0, 1);
        world.schedule_command(world.tick, Command::Face { units, direction });
        steps_until_taking_cover(&mut world, id);
        let post = match unit(&world, id).state {
            UnitState::TakingCover { post } => post,
            _ => panic!("только что шёл к укрытию"),
        };
        // Соседняя клетка слева или справа: до них поровну, меньший номер.
        assert_eq!(post, point(19, 19), "случай {who}");
    }
}

#[test]
fn squad_stops_when_its_cover_is_taken_on_the_way() {
    let mut world = world_on(map_with_wall(low_wall));
    let id = squad(&mut world, point(21, 5));
    silent_enemy(&mut world, point(21, 60));
    order_move(&mut world, id, point(21, 15));
    steps_until_taking_cover(&mut world, id);
    let friend = squad(&mut world, point(21, 19));
    steps(&mut world, 2);
    let post = unit(&world, id).position;
    assert_eq!(unit(&world, id).state, UnitState::Standing { post });
    steps(&mut world, 100);
    assert_eq!(unit(&world, id).position, post);
    assert_eq!(unit(&world, friend).position, point(21, 19));
}

#[test]
fn squad_gives_up_when_a_friend_holds_it_on_the_way() {
    // Проход в одну клетку. Отряд идёт по нему вверх, к кустам, а свой
    // едет сверху вниз. Разойтись негде, и без отказа от укрытия оба
    // давили бы друг на друга вечно.
    let mut map = Map::new(32, 32);
    for y in 4..20 {
        high_wall(&mut map, cell(9, y));
        high_wall(&mut map, cell(11, y));
    }
    bushes(&mut map, cell(10, 9));
    let mut world = world_on(map);
    let id = squad(&mut world, point(21, 9));
    let friend = squad(&mut world, point(21, 23));
    silent_enemy(&mut world, point(21, 62));
    order_move(&mut world, id, point(21, 14));
    let goal = point(41, 3);
    order_move(&mut world, friend, goal);
    steps_until_taking_cover(&mut world, id);
    steps(&mut world, 30);
    assert!(is_taking_cover(&world, id), "дошёл, затора нет");
    steps(&mut world, 120);
    assert!(!is_taking_cover(&world, id));
    steps(&mut world, 600);
    assert_eq!(unit(&world, friend).position, goal);
}

// --- Хеш и случайные бои ---

#[test]
fn hash_tells_taking_cover_from_returning() {
    let world_with = |state: UnitState| {
        let mut world = World::new(0, Map::new(8, 8));
        let id = squad(&mut world, point(1, 1));
        let unit = world.units.get_mut(id).expect("жив");
        unit.path = vec![point(5, 5)];
        unit.state = state;
        world.hash()
    };
    let hashes = [
        world_with(UnitState::Returning { post: point(5, 5) }),
        world_with(UnitState::TakingCover { post: point(5, 5) }),
        world_with(UnitState::TakingCover { post: point(6, 5) }),
        world_with(UnitState::TakingCover { post: point(5, 6) }),
    ];
    for first in 0..hashes.len() {
        for second in (first + 1)..hashes.len() {
            assert_ne!(hashes[first], hashes[second], "{first} и {second}");
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Отряды двух сторон едут по случайной карте со стенами, стенками
    /// и кустами. Инварианты проверяет каждый `step()`. Кто встал после
    /// одного приказа, укрытие меняет не больше раза, и через 20 секунд
    /// никто к нему уже не идёт.
    #[test]
    fn squads_settle_down_on_random_maps(
        cells in prop::collection::vec(0u8..40, 24 * 24),
        members in prop::collection::vec((2i32..46, 2i32..46, any::<bool>()), 2..12),
        orders in prop::collection::vec((2i32..46, 2i32..46, any::<bool>()), 2),
    ) {
        let mut map = Map::new(24, 24);
        for (number, kind) in cells.iter().enumerate() {
            let place = cell(number as u32 % 24, number as u32 / 24);
            match kind {
                0 | 1 => high_wall(&mut map, place),
                2 | 3 => low_wall(&mut map, place),
                4 | 5 => bushes(&mut map, place),
                _ => {}
            }
        }
        let mut world = world_on(map);
        let mut sides = [Vec::new(), Vec::new()];
        for &(x, y, is_second) in &members {
            let side = if is_second { Side::Second } else { Side::First };
            let id = world.create_unit(point(x, y), UnitKind::Infantry, side);
            sides[usize::from(is_second)].push(id);
        }
        for (units, &(x, y, is_attack)) in sides.iter().zip(&orders) {
            let units = units.clone();
            let target = point(x, y);
            let command = if is_attack {
                Command::AttackMove { units, target }
            } else {
                Command::MoveGroup { units, target }
            };
            world.schedule_command(Tick::from_raw(0), command);
        }
        let ids: Vec<UnitId> = world.units.iter().map(|unit| unit.id).collect();
        let mut departures = vec![0; ids.len()];
        for tick in 0..900 {
            let before: Vec<bool> = ids.iter().map(|id| is_taking_cover(&world, *id)).collect();
            world.step();
            for (number, id) in ids.iter().enumerate() {
                let is_going = is_taking_cover(&world, *id);
                if is_going && !before[number] {
                    departures[number] += 1;
                }
                prop_assert!(!is_going || tick < 600, "{id:?} ещё идёт к укрытию");
            }
        }
        prop_assert!(departures.iter().all(|count| *count <= 1), "{departures:?}");
    }
}
