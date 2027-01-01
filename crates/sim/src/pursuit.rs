//! Погоня: стоящий без приказа сам подъезжает к врагу, до которого
//! не достаёт, но не дальше предела от своего поста.
//!
//! Предел зависит от режима (`stance.rs`) и лежит в параметрах игры.
//! Здесь выбирается, за кем и в какую точку ехать, а решает и ведёт юнита
//! `attack.rs`. Обратно на пост его возвращает `post_return.rs`.
//!
//! Куда ехать. К врагу, а если он дальше предела от поста, то в точку
//! на самом пределе, на прямой от поста к врагу. И юнит, и эта точка лежат
//! в круге вокруг поста, а отрезок между двумя точками круга из него
//! не выходит. Поэтому юнит не выезжает за предел сам, и отдельное правило
//! «слишком далеко, назад» не нужно: с ним он метался бы на границе.
//!
//! За каким врагом. За ближайшим из тех, кого из круга можно достать:
//! враг не дальше предела плюс `stop_distance` от поста. Оценка
//! из `target_choice.rs` здесь не годится, она рассчитана на врагов
//! на дальности оружия.
//!
//! Только по прямой. С обычным поиском пути юнит мог бы пойти в обход
//! стены, выйти за предел, вернуться на пост и начать сначала. Зато
//! за угол он не заглянет. И только туда, откуда врага видно: иначе юнит
//! упёрся бы в стену, за которой тот стоит, и ждал бы там зря. То же
//! со стоящими своими (`friends_in_line.rs`): задний ряд выходит вперёд,
//! только если оттуда сможет стрелять.

use crate::armor::expected_damage;
use crate::fixed::Fixed;
use crate::friends_in_line::{Friends, danger_margin, friends_around, is_clear_of_friends};
use crate::game_data::GameData;
use crate::line_of_fire::can_fire_at;
use crate::movement::skip_clearance;
use crate::spatial_grid::SpatialGrid;
use crate::stance::Stance;
use crate::unit::{Unit, UnitId};
use crate::vec2::Vec2Fixed;
use crate::wide_way::is_wide_way_clear;
use crate::world::World;

/// За кем и куда ехать.
pub struct Pursuit {
    pub target: UnitId,
    pub point: Vec2Fixed,
}

/// На каком расстоянии от цели встаёт едущий к ней. Чуть ближе дальности
/// оружия: иначе за уходящей целью он трогался бы и вставал каждый тик.
pub fn stop_distance(range: Fixed) -> Fixed {
    range * Fixed::from_ratio(19, 20)
}

/// Предел погони для режима. `None`: юнит в этом режиме с места не сходит.
/// Функция открыта для клиента: он рисует этот предел (`combat_debug.rs`).
pub fn chase_limit(game_data: &GameData, stance: Stance) -> Option<Fixed> {
    let limit = match stance {
        Stance::Defensive => game_data.defensive_chase,
        Stance::Aggressive => game_data.aggressive_chase,
        Stance::HoldPosition | Stance::HoldFire => return None,
    };
    if limit == Fixed::ZERO {
        None
    } else {
        Some(limit)
    }
}

/// Погоня для юнита, чьё место в точке `post`. `None`: ехать не за кем,
/// нельзя или нечем стрелять. Врагов на дальности оружия вызывающий
/// проверяет раньше: они важнее.
///
/// `grid` построена из нынешних позиций.
pub fn choose_pursuit(
    world: &World,
    grid: &SpatialGrid,
    unit: &Unit,
    post: Vec2Fixed,
) -> Option<Pursuit> {
    // Без гусеницы не уехать, а без орудия незачем: ремонта лучше ждать
    // на своём месте.
    if !unit.can_drive() || !unit.is_gun_working() {
        return None;
    }
    let limit = chase_limit(&world.game_data, unit.stance)?;
    let weapon = world.game_data.weapon_of(unit.kind)?;

    let reach = limit + stop_distance(weapon.range);
    let friends = friends_around(
        world,
        grid,
        unit,
        post,
        reach + danger_margin(weapon),
        Friends::Standing,
    );

    let mut best: Option<(Pursuit, Fixed)> = None;
    // Соседи идут по порядку номеров: при равенстве остаётся первый.
    for id in grid.units_in_radius(post, reach) {
        let enemy = match world.units.get(id) {
            Some(enemy) => enemy,
            None => panic!("choose_pursuit: {id:?} is not in the world: the grid is stale"),
        };
        if enemy.side == unit.side {
            continue;
        }
        // Ехать к тому, кому не навредить, незачем. Пока едет, враг может
        // повернуться: это юнит увидит, когда подумает снова.
        if expected_damage(&world.game_data, weapon, unit, enemy) == 0 {
            continue;
        }
        let distance = (enemy.position - unit.position).length();
        // Навесом по нему не попасть, а подъехав, юнит станет ещё ближе.
        if distance < weapon.min_range() {
            continue;
        }
        // Навесом он и так достаёт, а молчит из-за своих рядом с врагом.
        // Подъезжать незачем: их надо ждать.
        if weapon.lob.is_some() && distance <= stop_distance(weapon.range) {
            continue;
        }
        let is_nearer = match &best {
            Some((_, best_distance)) => distance < *best_distance,
            None => true,
        };
        if !is_nearer {
            continue;
        }
        let point = nearest_allowed_point(post, enemy.position, limit);
        // Дорога, стены и свои проверяются последними: это самые долгие проверки.
        if is_wide_way_clear(&world.map, unit.position, point, skip_clearance())
            && can_fire_at(&world.map, weapon, point, enemy.position)
            && is_clear_of_friends(&friends, weapon, point, enemy.position)
        {
            best = Some((Pursuit { target: id, point }, distance));
        }
    }
    best.map(|(pursuit, _)| pursuit)
}

/// Точка `wanted`, а если она дальше `limit` от поста, то точка
/// на расстоянии `limit` в ту же сторону.
fn nearest_allowed_point(post: Vec2Fixed, wanted: Vec2Fixed, limit: Fixed) -> Vec2Fixed {
    let offset = wanted - post;
    if offset.length() <= limit {
        return wanted;
    }
    match offset.normalize() {
        Some(direction) => post + direction.scale(limit),
        None => panic!("nearest_allowed_point: a vector longer than the limit has no direction"),
    }
}
