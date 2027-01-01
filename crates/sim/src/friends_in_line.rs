//! Свои на пути выстрела: не заденет ли он их.
//!
//! Прямому оружию мешает свой, через чей круг проходит отрезок от стрелка
//! до цели. Вид своего не важен: высоты в симуляции нет, и пехота закрывает
//! огонь даже танку. Кто стоит сбоку, позади стрелка или за целью, не мешает.
//!
//! Навесной снаряд по дороге никого не задевает, зато ранит своих там, куда
//! упадёт. Ему мешает свой, до которого взрыв может достать при самом
//! неудачном разбросе. Считаются места своих в тик выстрела: кто вбежит под уже
//! летящий снаряд, тот рискует сам.
//!
//! Стоящий и едущий свой это разное, поэтому вызывающий говорит, кого
//! считать (`Friends`). Выстрел (`firing.rs`) запрещает любой. А решения,
//! кого выбрать целью и ехать или стоять, меняет только стоящий: едущий уйдёт
//! с линии сам, и срываться из-за него с места незачем.
//!
//! Это правило для стрелка, а не для снаряда: уже летящий прямой снаряд
//! своих не задевает (`shell.rs`). Стены проверяет `line_of_fire.rs`.

use crate::enemy_hold::is_standing;
use crate::fixed::Fixed;
use crate::game_data::WeaponStats;
use crate::lobbed::scatter_radius;
use crate::spatial_grid::SpatialGrid;
use crate::unit::{UNIT_RADIUS, Unit};
use crate::vec2::Vec2Fixed;
use crate::world::World;

/// Каких своих считать помехой.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Friends {
    All,
    Standing,
}

/// Место своего, которого нельзя задеть.
pub struct Friend {
    position: Vec2Fixed,
    radius: Fixed,
}

/// Свои юнита `shooter` не дальше `radius` от точки `center`, кроме него
/// самого. Список собирается один раз и служит для проверки многих целей:
/// спрашивать сетку о каждой цели отдельно впятеро удлиняло тик (замер
/// в шаге 8.6.2).
///
/// `grid` построена из нынешних позиций.
pub fn friends_around(
    world: &World,
    grid: &SpatialGrid,
    shooter: &Unit,
    center: Vec2Fixed,
    radius: Fixed,
    friends: Friends,
) -> Vec<Friend> {
    let mut found = Vec::new();
    for id in grid.units_in_radius(center, radius) {
        let unit = match world.units.get(id) {
            Some(unit) => unit,
            None => panic!("friends_around: {id:?} is not in the world: the grid is stale"),
        };
        if unit.side != shooter.side || unit.id == shooter.id {
            continue;
        }
        let counts = match friends {
            Friends::All => true,
            Friends::Standing => is_standing(unit),
        };
        if counts {
            found.push(Friend {
                position: unit.position,
                radius: unit.radius,
            });
        }
    }
    found
}

/// Как далеко за целью ещё могут стоять свои, которым выстрел опасен.
/// Прямому оружию за целью не мешает никто.
pub fn danger_margin(weapon: &WeaponStats) -> Fixed {
    match weapon.lob {
        Some(lob) => lob.scatter + lob.blast_radius + UNIT_RADIUS + rounding_margin(),
        None => Fixed::ZERO,
    }
}

/// Сотая доля метра: закрывает округление длины.
fn rounding_margin() -> Fixed {
    Fixed::from_ratio(1, 100)
}

/// Не заденет ли выстрел из точки `from` в `to` кого-то из `friends`.
pub fn is_clear_of_friends(
    friends: &[Friend],
    weapon: &WeaponStats,
    from: Vec2Fixed,
    to: Vec2Fixed,
) -> bool {
    let path = to - from;
    let length = path.length();
    match weapon.lob {
        Some(lob) => {
            let blast = scatter_radius(&lob, length, weapon.range) + lob.blast_radius;
            friends.iter().all(|friend| {
                let distance = (friend.position - to).length();
                distance > blast + friend.radius + rounding_margin()
            })
        }
        None => match path.normalize() {
            Some(direction) => friends
                .iter()
                .all(|friend| !is_on_the_way(from, direction, length, friend)),
            // Стрелок и цель в одной точке: между ними никого нет.
            None => true,
        },
    }
}

/// То же для одного выстрела юнита с его нынешнего места: свои собираются
/// здесь же, только вокруг самой линии или места взрыва.
pub fn is_shot_clear_of_friends(
    world: &World,
    grid: &SpatialGrid,
    shooter: &Unit,
    weapon: &WeaponStats,
    to: Vec2Fixed,
    friends: Friends,
) -> bool {
    let from = shooter.position;
    let path = to - from;
    let (center, radius) = match weapon.lob {
        Some(lob) => {
            let scatter = scatter_radius(&lob, path.length(), weapon.range);
            (to, scatter + lob.blast_radius)
        }
        // Круг, в который помещается вся линия.
        None => {
            let half = path.scale(Fixed::from_ratio(1, 2));
            (from + half, half.length())
        }
    };
    let radius = radius + UNIT_RADIUS + rounding_margin();
    let friends = friends_around(world, grid, shooter, center, radius, friends);
    is_clear_of_friends(&friends, weapon, from, to)
}

/// Проходит ли отрезок длины `length` из точки `from` через круг своего,
/// центр которого лежит между концами отрезка. Касание края считается.
fn is_on_the_way(from: Vec2Fixed, direction: Vec2Fixed, length: Fixed, friend: &Friend) -> bool {
    let to_friend = friend.position - from;
    let along = direction.dot(to_friend);
    let aside = direction.perp_dot(to_friend).abs();
    along > Fixed::ZERO && along < length && aside <= friend.radius
}
