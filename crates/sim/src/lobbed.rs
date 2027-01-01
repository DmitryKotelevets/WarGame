//! Навесной снаряд: летит через стены и юнитов в точку и взрывается там.
//!
//! Оружие с `WeaponStats::lob` целится как пушка, но снаряд не ищет врага
//! на пути. Он долетает до своей точки и ранит всех вокруг: врагов, своих
//! и самого стрелка. Летит он сверху, поэтому бьёт в крышу (`armor.rs`).
//!
//! Точка случайна. Она лежит внутри круга вокруг места прицеливания,
//! и круг тем больше, чем дальше стреляют. Против едущего по прямой это
//! единственное, что мешает попасть: упреждение у навеса то же, что у пушки.
//!
//! Урон вплотную полный, к краю взрыва падает до половины. Ровный урон
//! по всему кругу сделал бы его край таким же смертельным, как середина.
//!
//! Двигает снаряд `shell.rs`, как и прямой. Высоты в симуляции нет: дугу
//! рисует клиент.

use crate::armor::strike_top;
use crate::event::Hit;
use crate::fixed::{FRACTION_BITS, Fixed};
use crate::game_data::LobStats;
use crate::rng::Rng;
use crate::shell::Shell;
use crate::spatial_grid::SpatialGrid;
use crate::target_choice::closeness;
use crate::unit::{Side, UNIT_RADIUS, UnitId};
use crate::vec2::Vec2Fixed;
use crate::world::World;

/// Чем навесной снаряд отличается от прямого.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Lob {
    /// Радиус взрыва. Записан при выстреле, как и урон.
    pub blast_radius: Fixed,
    /// Сколько тиков снаряд летит всего. На полёт не влияет: по этому числу
    /// клиент рисует дугу.
    pub flight_ticks: u32,
}

/// Выстрел навесом, у которого ещё не решено, куда ляжет снаряд.
pub struct Launch {
    pub shooter: UnitId,
    pub side: Side,
    pub from: Vec2Fixed,
    /// Куда целились, уже с упреждением.
    pub aim: Vec2Fixed,
    /// Скорость снаряда, единиц мира за тик.
    pub speed: Fixed,
    /// Дальность оружия: от неё считается разброс.
    pub range: Fixed,
    pub damage: u32,
    pub penetration: u32,
    pub lob: LobStats,
}

/// Радиус круга, в который ляжет снаряд, если стрелять на `distance`.
/// Круг растёт с расстоянием: `scatter` это его радиус на полной дальности.
pub fn scatter_radius(lob: &LobStats, distance: Fixed, range: Fixed) -> Fixed {
    lob.scatter * distance / range
}

/// Снаряд этого выстрела. Берёт из `rng` случайную точку падения.
pub fn launch(rng: &mut Rng, shot: &Launch) -> Shell {
    let distance = (shot.aim - shot.from).length();
    let radius = scatter_radius(&shot.lob, distance, shot.range);
    let landing = shot.aim + random_in_circle(rng).scale(radius);

    let path = landing - shot.from;
    let flight_ticks = flight_ticks(path.length(), shot.speed);
    // Шаг подгоняется под целое число тиков: снаряд ложится ровно в точку.
    // Делится каждая координата, а не умножается на 1/тики: там округление
    // дроби выросло бы во столько раз, сколько тиков в полёте.
    let ticks = Fixed::from_int(flight_ticks);
    let step = Vec2Fixed::new(path.x / ticks, path.y / ticks);
    Shell {
        position: shot.from,
        step,
        side: shot.side,
        ticks_left: flight_ticks.unsigned_abs(),
        damage: shot.damage,
        penetration: shot.penetration,
        shooter: shot.shooter,
        lob: Some(Lob {
            blast_radius: shot.lob.blast_radius,
            flight_ticks: flight_ticks.unsigned_abs(),
        }),
    }
}

/// За сколько тиков снаряд пролетит `distance`: с округлением вверх
/// и не меньше одного.
fn flight_ticks(distance: Fixed, speed: Fixed) -> i32 {
    let whole = match i32::try_from((distance / speed).floor_to_int()) {
        Ok(whole) => whole,
        Err(_) => panic!("flight_ticks: {distance:?} at {speed:?} per tick is too long"),
    };
    let ticks = if speed * Fixed::from_int(whole) < distance {
        whole + 1
    } else {
        whole
    };
    ticks.max(1)
}

/// Случайная точка внутри круга радиуса 1, все места равновероятны.
///
/// Берётся точка в квадрате вокруг круга, а если она попала в угол мимо
/// круга, бросок повторяется. Угла и синуса в `Fixed` нет, а так они
/// и не нужны. Повторов мало: мимо круга ложится пятая часть точек.
fn random_in_circle(rng: &mut Rng) -> Vec2Fixed {
    loop {
        let point = Vec2Fixed::new(random_coordinate(rng), random_coordinate(rng));
        if point.length_squared() <= Fixed::ONE {
            return point;
        }
    }
}

/// Случайное число от -1 до 1.
fn random_coordinate(rng: &mut Rng) -> Fixed {
    // 32 случайных бита как дробная часть `Fixed` это число от 0 до 1.
    let part = Fixed::from_raw(i64::from(rng.next_u32()));
    part * Fixed::from_int(2) - Fixed::ONE
}

/// Попадания от взрыва снаряда `shell` в точке `center`: все, чей круг задет,
/// по порядку номеров.
pub fn explode(
    world: &World,
    grid: &SpatialGrid,
    shell: &Shell,
    blast_radius: Fixed,
    center: Vec2Fixed,
) -> Vec<Hit> {
    let mut hits = Vec::new();
    for id in grid.units_in_radius(center, blast_radius + UNIT_RADIUS) {
        let unit = match world.units.get(id) {
            Some(unit) => unit,
            None => panic!("explode: {id:?} is not in the world: the grid is stale"),
        };
        // Считается до края юнита: взрыв вплотную это полный урон.
        let gap = ((unit.position - center).length() - unit.radius).max(Fixed::ZERO);
        if gap > blast_radius {
            continue;
        }
        let damage = part_of(shell.damage, closeness(gap, blast_radius));
        hits.push(Hit {
            shooter: shell.shooter,
            target: id,
            position: unit.position,
            flight: None,
            strike: strike_top(&world.game_data, unit, damage, shell.penetration),
        });
    }
    hits
}

/// Доля `share` (от 0 до 1) от урона, с округлением вниз.
fn part_of(damage: u32, share: Fixed) -> u32 {
    // Целыми числами: урон из файла может не поместиться в `Fixed`.
    let raw = (i128::from(damage) * i128::from(share.raw())) >> FRACTION_BITS;
    match u32::try_from(raw) {
        Ok(part) => part,
        Err(_) => panic!("part_of: {share:?} of {damage} is not a part of it"),
    }
}
