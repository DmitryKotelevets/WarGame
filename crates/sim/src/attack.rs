//! Атака: подъехать к врагу на дальность оружия и встать к нему лицом.
//!
//! Стрельбы пока нет (шаги 7.5-7.6): юнит только занимает позицию.
//! Два приказа:
//! - `Command::Attack`, «атакуй этого»: юнит едет за целью, куда бы она
//!   ни ушла, пока цель есть в мире. Предел преследования это шаг 7.9.
//! - `Command::AttackMove`, «иди с атакой»: юнит едет к точке и встаёт,
//!   как только враг оказался на дальности. Врага, ушедшего с дальности,
//!   он не догоняет, а едет дальше.
//!
//! Целью становится ближайший враг. Выбор по оценке (угроза, оружие)
//! и обдумывание не каждый тик это шаг 7.4. Стоящий без приказа сам пока
//! не атакует: это тоже выбор цели.
//!
//! Дальность меряется между центрами по прямой, стены не мешают: линия
//! огня это шаг 8.6.
//!
//! Цель хранится номером (`UnitId`), а не ссылкой: погибшего хранилище
//! просто не найдёт. Чтобы понять, где цель, юнит смотрит на неё каждый
//! тик, а путь заново ищет, только когда она отошла от его конца
//! на `repath_distance`.
//!
//! Для детерминизма: сначала решения для всех по позициям начала тика,
//! потом они применяются.

use crate::fixed::Fixed;
use crate::path_queue::PathRequest;
use crate::spatial_grid::SpatialGrid;
use crate::turning::turn_towards;
use crate::unit::{UNIT_RADIUS, Unit, UnitId, UnitKind, UnitState};
use crate::unit_store::UnitStore;
use crate::vec2::Vec2Fixed;
use crate::wall_push::push_out_of_walls;
use crate::world::World;

/// На сколько цель должна отойти от конца пути, чтобы искать новый.
/// Намного меньше дальности оружия: юнит встанет раньше, чем доедет
/// до устаревшей точки.
fn repath_distance() -> Fixed {
    Fixed::from_int(4)
}

/// Что решено для одного юнита в этом тике.
enum Decision {
    /// Цель на дальности: стоять и поворачиваться к ней.
    Aim {
        target: UnitId,
        goal: Option<Vec2Fixed>,
    },
    /// Цель далеко: ехать к этой точке, состояние прежнее.
    Chase(Vec2Fixed),
    /// Врагов на дальности больше нет: ехать дальше к точке приказа.
    Resume(Vec2Fixed),
    /// Атаковать некого или нечем: встать здесь.
    Stand,
}

/// Система: ведёт атакующих и замечает врагов у идущих с атакой.
/// В `World::step()` идёт после команд и перед запросами пути: запрос
/// этого тика очередь успевает обслужить в этом же тике, и техника
/// не теряет скорость.
///
/// `grid` должна быть построена из нынешних позиций юнитов.
pub fn update_attacks(world: &mut World, grid: &SpatialGrid) {
    // Проход 1: только чтение.
    let waiting = world.path_queue.waiting_units();
    let mut decisions: Vec<(UnitId, Decision)> = Vec::new();
    for unit in world.units.iter() {
        let is_waiting = waiting.contains(&unit.id);
        if let Some(decision) = decide(world, grid, unit, is_waiting) {
            decisions.push((unit.id, decision));
        }
    }

    // Проход 2: решения применяются.
    for (id, decision) in decisions {
        apply(world, id, decision);
    }
}

/// Решение для одного юнита; `None`: оставить всё как есть.
fn decide(world: &World, grid: &SpatialGrid, unit: &Unit, is_waiting: bool) -> Option<Decision> {
    let range = weapon_range(world, unit.kind);
    match unit.state {
        UnitState::Standing { .. } | UnitState::Moving | UnitState::Returning { .. } => None,
        UnitState::AttackMoving => {
            // Пока путь ищется, конца пути нет, и запомнить, куда ехать
            // после боя, нечего: юнит осмотрится, когда тронется.
            let goal = unit.destination()?;
            let target = nearest_enemy(&world.units, grid, unit, range?)?;
            Some(Decision::Aim {
                target,
                goal: Some(goal),
            })
        }
        UnitState::Attacking {
            target,
            goal: Some(goal),
        } => {
            // Безоружным юнит стал из-за правки файла параметров.
            let range = match range {
                Some(range) => range,
                None => return Some(Decision::Resume(goal)),
            };
            // Своей цели юнит верен, пока она на дальности. Потом берёт
            // ближайшую, а если и такой нет, едет дальше.
            let target = match world.units.get(target) {
                Some(enemy) if (enemy.position - unit.position).length() <= range => Some(target),
                Some(_) | None => nearest_enemy(&world.units, grid, unit, range),
            };
            match target {
                Some(target) => Some(Decision::Aim {
                    target,
                    goal: Some(goal),
                }),
                None => Some(Decision::Resume(goal)),
            }
        }
        UnitState::Attacking { target, goal: None } => {
            let (enemy, range) = match (world.units.get(target), range) {
                (Some(enemy), Some(range)) => (enemy, range),
                (None, _) | (_, None) => return Some(Decision::Stand),
            };
            decide_chase(world, unit, enemy, range, is_waiting)
        }
    }
}

/// Решение для юнита, которому приказано атаковать именно `enemy`.
fn decide_chase(
    world: &World,
    unit: &Unit,
    enemy: &Unit,
    range: Fixed,
    is_waiting: bool,
) -> Option<Decision> {
    let is_chasing = is_waiting || !unit.path.is_empty();
    // Едущий подъезжает чуть ближе дальности: иначе за уходящей целью
    // он трогался бы и вставал каждый тик.
    let stop_distance = if is_chasing {
        range * Fixed::from_ratio(19, 20)
    } else {
        range
    };
    if (enemy.position - unit.position).length() <= stop_distance {
        return Some(Decision::Aim {
            target: enemy.id,
            goal: None,
        });
    }
    if is_waiting {
        return None;
    }
    // К врагу у стены вплотную не подъехать, поэтому точка отодвигается,
    // как у обычного приказа.
    let point = push_out_of_walls(&world.map, enemy.position, UNIT_RADIUS);
    match unit.destination() {
        Some(end) if (end - point).length() <= repath_distance() => None,
        Some(_) | None => Some(Decision::Chase(point)),
    }
}

fn apply(world: &mut World, id: UnitId, decision: Decision) {
    // Позиция цели нужна до того, как юнит откроется для записи.
    let target_position = match &decision {
        Decision::Aim { target, .. } => match world.units.get(*target) {
            Some(target) => Some(target.position),
            None => panic!("update_attacks: target {target:?} was in the world a moment ago"),
        },
        Decision::Chase(_) | Decision::Resume(_) | Decision::Stand => None,
    };
    let unit = match world.units.get_mut(id) {
        Some(unit) => unit,
        None => panic!("update_attacks: {id:?} was in the world a moment ago"),
    };
    // Что бы ни было решено, прежний путь больше не нужен.
    unit.path.clear();
    match decision {
        Decision::Aim { target, goal } => {
            world.path_queue.forget_unit(id);
            unit.speed = Fixed::ZERO;
            unit.state = UnitState::Attacking { target, goal };
            let to_target = target_position.map(|target| target - unit.position);
            // У юнитов в одной точке направления нет: курс прежний.
            if let Some(direction) = to_target.and_then(Vec2Fixed::normalize) {
                let turning = world.game_data.unit_stats(unit.kind).turning;
                unit.heading = turn_towards(unit.heading, direction, turning);
            }
        }
        Decision::Chase(target) => world.path_queue.add(PathRequest {
            unit: id,
            target,
            after: Vec::new(),
        }),
        Decision::Resume(target) => {
            unit.state = UnitState::AttackMoving;
            world.path_queue.add(PathRequest {
                unit: id,
                target,
                after: Vec::new(),
            });
        }
        Decision::Stand => {
            world.path_queue.forget_unit(id);
            unit.stand_here();
        }
    }
}

/// Применяет приказ `Command::Attack`.
pub fn order_attack(world: &mut World, units: &[UnitId], target: UnitId) {
    let target_side = match world.units.get(target) {
        Some(target) => target.side,
        // Цель погибла между приказом и его тиком: обычный случай.
        None => return,
    };
    for &id in units {
        let unit = match world.units.get_mut(id) {
            Some(unit) => unit,
            None => continue,
        };
        // Своих не атакуют; себя тоже: сторона та же.
        let is_armed = world.game_data.weapon_of(unit.kind).is_some();
        if unit.side == target_side || !is_armed {
            continue;
        }
        // Как у приказа ехать: прежний путь и прежний запрос отменяются.
        // Нужен ли новый путь, в этом же тике решит `update_attacks`.
        unit.drive_along(Vec::new());
        unit.group_order = None;
        unit.state = UnitState::Attacking { target, goal: None };
        world.path_queue.forget_unit(id);
    }
}

/// Дальность оружия вида `kind`. `None`: вид безоружен.
pub fn weapon_range(world: &World, kind: UnitKind) -> Option<Fixed> {
    world.game_data.weapon_of(kind).map(|weapon| weapon.range)
}

/// Ближайший враг юнита не дальше `range`. При равных расстояниях меньший
/// номер.
fn nearest_enemy(
    units: &UnitStore,
    grid: &SpatialGrid,
    unit: &Unit,
    range: Fixed,
) -> Option<UnitId> {
    let mut nearest: Option<(UnitId, Fixed)> = None;
    // Соседи идут по порядку номеров: при равенстве остаётся первый.
    for id in grid.units_in_radius(unit.position, range) {
        let other = match units.get(id) {
            Some(other) => other,
            None => panic!("update_attacks: {id:?} is not in the world: the grid is stale"),
        };
        if other.side == unit.side {
            continue;
        }
        let distance = (other.position - unit.position).length();
        let is_nearer = match nearest {
            Some((_, nearest_distance)) => distance < nearest_distance,
            None => true,
        };
        if is_nearer {
            nearest = Some((id, distance));
        }
    }
    nearest.map(|(id, _)| id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Command;
    use crate::map::Map;
    use crate::unit::Side;
    use proptest::prelude::*;

    fn point(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::from_ints(x, y)
    }

    fn flat_world() -> World {
        World::new(0, Map::new(64, 64))
    }

    fn unit(world: &World, id: UnitId) -> &Unit {
        world.units.get(id).expect("юнит никто не удалял")
    }

    fn spawn(world: &mut World, x: i32, y: i32, kind: UnitKind, side: Side) -> UnitId {
        world.create_unit(point(x, y), kind, side)
    }

    fn order(world: &mut World, command: Command) {
        world.schedule_command(world.tick, command);
    }

    fn steps(world: &mut World, count: u32) {
        for _ in 0..count {
            world.step();
        }
    }

    fn distance(world: &World, first: UnitId, second: UnitId) -> Fixed {
        (unit(world, first).position - unit(world, second).position).length()
    }

    /// Дальность оружия вида в образцовых параметрах.
    fn range(world: &World, kind: UnitKind) -> Fixed {
        weapon_range(world, kind).expect("образцовые виды вооружены")
    }

    #[test]
    fn attacker_drives_into_range_stops_and_faces_the_target() {
        for kind in [UnitKind::Infantry, UnitKind::Vehicle] {
            let mut world = flat_world();
            let attacker = spawn(&mut world, 10, 10, kind, Side::First);
            let target = spawn(&mut world, 90, 40, UnitKind::Infantry, Side::Second);
            order(
                &mut world,
                Command::Attack {
                    units: vec![attacker],
                    target,
                },
            );
            steps(&mut world, 600);

            let attacking = UnitState::Attacking { target, goal: None };
            assert_eq!(unit(&world, attacker).state, attacking);
            assert!(unit(&world, attacker).path.is_empty());
            assert_eq!(unit(&world, attacker).speed, Fixed::ZERO);
            let gap = distance(&world, attacker, target);
            let range = range(&world, kind);
            assert!(gap <= range, "{kind:?}: {gap:?}");
            // Встал, как только подъехал, а не вплотную.
            assert!(gap > range * Fixed::from_ratio(4, 5), "{kind:?}: {gap:?}");
            let to_target = (unit(&world, target).position - unit(&world, attacker).position)
                .normalize()
                .expect("юниты в разных точках");
            let cosine = unit(&world, attacker).heading.dot(to_target);
            assert!(cosine > Fixed::from_ratio(999, 1000), "{kind:?}");
        }
    }

    #[test]
    fn attacker_in_range_only_turns() {
        let mut world = flat_world();
        let attacker = spawn(&mut world, 40, 40, UnitKind::Vehicle, Side::First);
        // За спиной: новый юнит смотрит в +x.
        let target = spawn(&mut world, 20, 40, UnitKind::Infantry, Side::Second);
        order(
            &mut world,
            Command::Attack {
                units: vec![attacker],
                target,
            },
        );
        steps(&mut world, 10);
        assert_eq!(unit(&world, attacker).position, point(40, 40));
        let heading = unit(&world, attacker).heading;
        assert_ne!(heading, point(1, 0));
        assert_ne!(heading, point(-1, 0));
        steps(&mut world, 60);
        assert_eq!(unit(&world, attacker).heading, point(-1, 0));
        assert_eq!(unit(&world, attacker).position, point(40, 40));
    }

    #[test]
    fn attacker_follows_a_target_that_drives_away() {
        let mut world = flat_world();
        let attacker = spawn(&mut world, 10, 10, UnitKind::Vehicle, Side::First);
        let target = spawn(&mut world, 30, 10, UnitKind::Infantry, Side::Second);
        order(
            &mut world,
            Command::Attack {
                units: vec![attacker],
                target,
            },
        );
        let away = Command::MoveTo {
            unit: target,
            target: point(120, 100),
        };
        order(&mut world, away);
        steps(&mut world, 1000);
        assert_eq!(unit(&world, target).position, point(120, 100));
        assert!(distance(&world, attacker, target) <= range(&world, UnitKind::Vehicle));
        assert!(unit(&world, attacker).path.is_empty());
    }

    #[test]
    fn attacker_stands_when_the_target_is_gone() {
        let mut world = flat_world();
        let attacker = spawn(&mut world, 10, 10, UnitKind::Infantry, Side::First);
        let target = spawn(&mut world, 100, 10, UnitKind::Infantry, Side::Second);
        order(
            &mut world,
            Command::Attack {
                units: vec![attacker],
                target,
            },
        );
        steps(&mut world, 40);
        assert!(!unit(&world, attacker).path.is_empty());
        world.units.mark_for_removal(target);
        steps(&mut world, 2);
        let here = unit(&world, attacker).position;
        assert_eq!(
            unit(&world, attacker).state,
            UnitState::Standing { post: here }
        );
        assert!(unit(&world, attacker).path.is_empty());
    }

    #[test]
    fn order_to_attack_a_friend_oneself_or_the_dead_changes_nothing() {
        let mut world = flat_world();
        let attacker = spawn(&mut world, 10, 10, UnitKind::Infantry, Side::First);
        let friend = spawn(&mut world, 90, 10, UnitKind::Infantry, Side::First);
        let dead = UnitId {
            index: 77,
            generation: 0,
        };
        for target in [attacker, friend, dead] {
            order(
                &mut world,
                Command::Attack {
                    units: vec![attacker],
                    target,
                },
            );
            steps(&mut world, 2);
            assert_eq!(
                unit(&world, attacker).state,
                UnitState::Standing {
                    post: point(10, 10)
                }
            );
        }
    }

    #[test]
    fn unarmed_unit_does_not_attack_and_attack_move_is_a_plain_move() {
        let mut world = flat_world();
        world.game_data.infantry.weapon = None;
        let attacker = spawn(&mut world, 10, 10, UnitKind::Infantry, Side::First);
        let target = spawn(&mut world, 30, 20, UnitKind::Infantry, Side::Second);
        order(
            &mut world,
            Command::Attack {
                units: vec![attacker],
                target,
            },
        );
        steps(&mut world, 1);
        let post = point(10, 10);
        assert_eq!(unit(&world, attacker).state, UnitState::Standing { post });

        order(
            &mut world,
            Command::AttackMove {
                units: vec![attacker],
                target: point(60, 10),
            },
        );
        steps(&mut world, 300);
        assert_eq!(unit(&world, attacker).position, point(60, 10));
    }

    #[test]
    fn target_behind_a_solid_wall_is_given_up() {
        let mut map = Map::new(64, 64);
        for y in 0..64 {
            map.set_passable(crate::map::CellCoord { x: 32, y }, false);
        }
        let mut world = World::new(0, map);
        let attacker = spawn(&mut world, 10, 10, UnitKind::Infantry, Side::First);
        let target = spawn(&mut world, 110, 10, UnitKind::Infantry, Side::Second);
        order(
            &mut world,
            Command::Attack {
                units: vec![attacker],
                target,
            },
        );
        steps(&mut world, 5);
        let post = point(10, 10);
        assert_eq!(unit(&world, attacker).state, UnitState::Standing { post });
    }

    #[test]
    fn attack_move_without_enemies_arrives_like_a_plain_move() {
        let mut plain = flat_world();
        let mut attacking = flat_world();
        let mut ids = Vec::new();
        for number in 0..5 {
            for world in [&mut plain, &mut attacking] {
                let kind = UnitKind::Vehicle;
                ids.push(spawn(world, 10, 10 + number * 4, kind, Side::First));
            }
        }
        // Номера в обоих мирах одинаковые, каждый попал в список дважды.
        ids.dedup();
        let units = ids;
        let target = point(80, 60);
        order(
            &mut plain,
            Command::MoveGroup {
                units: units.clone(),
                target,
            },
        );
        order(
            &mut attacking,
            Command::AttackMove {
                units: units.clone(),
                target,
            },
        );
        for _ in 0..600 {
            plain.step();
            attacking.step();
            for id in &units {
                assert_eq!(unit(&plain, *id).position, unit(&attacking, *id).position);
            }
        }
        for id in &units {
            assert!(matches!(
                unit(&attacking, *id).state,
                UnitState::Standing { .. }
            ));
        }
    }

    #[test]
    fn attack_move_stops_at_the_enemy_and_goes_on_when_it_is_gone() {
        let mut world = flat_world();
        let attacker = spawn(&mut world, 10, 10, UnitKind::Infantry, Side::First);
        let enemy = spawn(&mut world, 60, 14, UnitKind::Infantry, Side::Second);
        let goal = point(110, 10);
        order(
            &mut world,
            Command::AttackMove {
                units: vec![attacker],
                target: goal,
            },
        );
        steps(&mut world, 20);
        assert_eq!(unit(&world, attacker).state, UnitState::AttackMoving);
        steps(&mut world, 280);
        let engaged = UnitState::Attacking {
            target: enemy,
            goal: Some(goal),
        };
        assert_eq!(unit(&world, attacker).state, engaged);
        let gap = distance(&world, attacker, enemy);
        let range = range(&world, UnitKind::Infantry);
        assert!(gap <= range && gap > range - Fixed::ONE, "{gap:?}");

        world.units.mark_for_removal(enemy);
        steps(&mut world, 600);
        assert_eq!(unit(&world, attacker).position, goal);
        assert_eq!(
            unit(&world, attacker).state,
            UnitState::Standing { post: goal }
        );
    }

    #[test]
    fn attack_move_does_not_chase_but_takes_the_next_enemy_in_range() {
        let mut world = flat_world();
        let attacker = spawn(&mut world, 10, 10, UnitKind::Infantry, Side::First);
        let near = spawn(&mut world, 30, 10, UnitKind::Infantry, Side::Second);
        let far = spawn(&mut world, 10, 35, UnitKind::Infantry, Side::Second);
        let goal = point(10, 120);
        order(
            &mut world,
            Command::AttackMove {
                units: vec![attacker],
                target: goal,
            },
        );
        steps(&mut world, 5);
        let state = |target| UnitState::Attacking {
            target,
            goal: Some(goal),
        };
        assert_eq!(unit(&world, attacker).state, state(near));
        let here = unit(&world, attacker).position;

        let leave = Command::MoveTo {
            unit: near,
            target: point(120, 10),
        };
        order(&mut world, leave);
        steps(&mut world, 200);
        assert_eq!(unit(&world, attacker).state, state(far));
        assert_eq!(unit(&world, attacker).position, here);

        // Ушёл и второй: юнит едет дальше.
        let leave = Command::MoveTo {
            unit: far,
            target: point(120, 35),
        };
        order(&mut world, leave);
        steps(&mut world, 700);
        assert_eq!(unit(&world, attacker).position, goal);
    }

    #[test]
    fn nearest_enemy_is_the_target_and_the_lower_index_breaks_a_tie() {
        let mut world = flat_world();
        let attacker = spawn(&mut world, 60, 60, UnitKind::Infantry, Side::First);
        spawn(&mut world, 62, 60, UnitKind::Infantry, Side::First);
        spawn(&mut world, 60, 80, UnitKind::Infantry, Side::Second);
        let first = spawn(&mut world, 60, 50, UnitKind::Infantry, Side::Second);
        spawn(&mut world, 60, 70, UnitKind::Infantry, Side::Second);
        let grid = SpatialGrid::build(&world.map, &world.units);
        let range = range(&world, UnitKind::Infantry);
        let found = nearest_enemy(&world.units, &grid, unit(&world, attacker), range);
        assert_eq!(found, Some(first));
    }

    #[test]
    fn new_order_replaces_the_attack() {
        let mut world = flat_world();
        let attacker = spawn(&mut world, 10, 10, UnitKind::Infantry, Side::First);
        let target = spawn(&mut world, 100, 10, UnitKind::Infantry, Side::Second);
        order(
            &mut world,
            Command::Attack {
                units: vec![attacker],
                target,
            },
        );
        steps(&mut world, 30);
        let back = Command::MoveTo {
            unit: attacker,
            target: point(10, 40),
        };
        order(&mut world, back);
        steps(&mut world, 300);
        assert_eq!(
            unit(&world, attacker).state,
            UnitState::Standing {
                post: point(10, 40)
            }
        );
    }

    #[test]
    fn attack_order_cancels_the_waiting_path_request() {
        let mut world = flat_world();
        let attacker = spawn(&mut world, 10, 10, UnitKind::Infantry, Side::First);
        let target = spawn(&mut world, 20, 10, UnitKind::Infantry, Side::Second);
        world.path_queue.add(PathRequest {
            unit: attacker,
            target: point(100, 100),
            after: Vec::new(),
        });
        order(
            &mut world,
            Command::Attack {
                units: vec![attacker],
                target,
            },
        );
        steps(&mut world, 5);
        assert!(world.path_queue.is_empty());
        assert_eq!(unit(&world, attacker).position, point(10, 10));
    }

    #[test]
    fn aiming_unit_forgets_its_path_request() {
        // Цель подошла сама, пока погоня ждала путь.
        let mut world = flat_world();
        let attacker = spawn(&mut world, 10, 10, UnitKind::Infantry, Side::First);
        let target = spawn(&mut world, 20, 10, UnitKind::Infantry, Side::Second);
        let unit = world
            .units
            .get_mut(attacker)
            .expect("юнит только что создан");
        unit.state = UnitState::Attacking { target, goal: None };
        world.path_queue.add(PathRequest {
            unit: attacker,
            target: point(100, 100),
            after: Vec::new(),
        });
        let grid = SpatialGrid::build(&world.map, &world.units);
        update_attacks(&mut world, &grid);
        assert!(world.path_queue.is_empty());
    }

    #[test]
    fn aiming_unit_stops_at_once() {
        let mut world = flat_world();
        let attacker = spawn(&mut world, 10, 10, UnitKind::Vehicle, Side::First);
        let target = spawn(&mut world, 20, 10, UnitKind::Infantry, Side::Second);
        let unit = world
            .units
            .get_mut(attacker)
            .expect("юнит только что создан");
        unit.drive_along(vec![point(100, 10)]);
        unit.speed = Fixed::ONE;
        unit.state = UnitState::Attacking { target, goal: None };
        let grid = SpatialGrid::build(&world.map, &world.units);
        update_attacks(&mut world, &grid);
        assert!(unit_is_still(&world, attacker));
    }

    fn unit_is_still(world: &World, id: UnitId) -> bool {
        unit(world, id).path.is_empty() && unit(world, id).speed == Fixed::ZERO
    }

    #[test]
    fn unarmed_unit_on_its_way_ignores_the_attack_order() {
        let mut world = flat_world();
        world.game_data.infantry.weapon = None;
        let unarmed = spawn(&mut world, 10, 10, UnitKind::Infantry, Side::First);
        let target = spawn(&mut world, 10, 60, UnitKind::Infantry, Side::Second);
        let go = Command::MoveTo {
            unit: unarmed,
            target: point(60, 10),
        };
        order(&mut world, go);
        steps(&mut world, 20);
        order(
            &mut world,
            Command::Attack {
                units: vec![unarmed],
                target,
            },
        );
        steps(&mut world, 5);
        assert_eq!(unit(&world, unarmed).state, UnitState::Moving);
        assert_eq!(unit(&world, unarmed).destination(), Some(point(60, 10)));
    }

    #[test]
    fn chasing_unit_keeps_its_path_close_to_the_target() {
        let mut world = flat_world();
        let attacker = spawn(&mut world, 10, 10, UnitKind::Infantry, Side::First);
        let target = spawn(&mut world, 100, 10, UnitKind::Vehicle, Side::Second);
        order(
            &mut world,
            Command::Attack {
                units: vec![attacker],
                target,
            },
        );
        let away = Command::MoveTo {
            unit: target,
            target: point(100, 100),
        };
        order(&mut world, away);
        for _ in 0..200 {
            world.step();
            let end = match unit(&world, attacker).destination() {
                Some(end) => end,
                None => continue,
            };
            let gap = (end - unit(&world, target).position).length();
            // Цель за тик после решения успевает отъехать ещё немного.
            assert!(gap <= repath_distance() + Fixed::ONE, "{gap:?}");
        }
    }

    proptest! {
        /// Те же юниты, созданные в обратном порядке, принимают те же
        /// решения: у каждого то же состояние (цель сверяется по месту)
        /// и тот же курс. Точки не повторяются, и равных расстояний нет:
        /// при них побеждает меньший номер.
        #[test]
        fn decisions_do_not_depend_on_unit_order(
            members in prop::collection::btree_map(
                0i32..60, (0i32..1000, any::<bool>()), 2..12,
            ),
        ) {
            let members: Vec<_> = members.into_iter().collect();
            let build = |order: &[usize]| {
                let mut world = flat_world();
                let mut ids = vec![None; members.len()];
                for &number in order {
                    let (x, (y, is_second)) = members[number];
                    let side = if is_second { Side::Second } else { Side::First };
                    // Дробные координаты: совпадающих расстояний не бывает.
                    let at = Vec2Fixed::new(
                        Fixed::from_ratio(x * 997 + y, 997),
                        Fixed::from_ratio(y * y % 60_013, 1009),
                    );
                    let id = world.create_unit(at, UnitKind::Infantry, side);
                    let unit = world.units.get_mut(id).expect("юнит только что создан");
                    unit.drive_along(vec![point(120, 120)]);
                    unit.state = UnitState::AttackMoving;
                    ids[number] = Some(id);
                }
                let grid = SpatialGrid::build(&world.map, &world.units);
                update_attacks(&mut world, &grid);
                let mut answers = Vec::new();
                for id in ids {
                    let unit = unit(&world, id.expect("номер каждого юнита записан"));
                    let target_at = match unit.state {
                        UnitState::Attacking { target, .. } => {
                            Some(world.units.get(target).expect("цель жива").position)
                        }
                        _ => None,
                    };
                    answers.push((target_at, unit.heading));
                }
                answers
            };
            let forward: Vec<usize> = (0..members.len()).collect();
            let backward: Vec<usize> = (0..members.len()).rev().collect();
            prop_assert_eq!(build(&forward), build(&backward));
        }
    }
}
