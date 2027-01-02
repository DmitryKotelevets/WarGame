//! Движение юнитов по пути.
//!
//! У юнита есть путь (`Unit::path`): точки, которые осталось пройти.
//! Каждый тик юнит делает шаг к первой из них; дойдя, убирает её
//! из пути и идёт к следующей. Сам путь
//! в обход препятствий считает очередь запросов пути (`path_queue.rs`).
//!
//! Вставать ровно в промежуточную точку юнит не обязан: как только путь
//! к следующей открыт, первая снимается (`skip_visible_points`). Иначе юнит,
//! которого соседи столкнули мимо точки, разворачивался бы к ней назад,
//! и толпа в узком проходе стояла бы вечно. В последнюю точку пути юнит
//! встаёт всегда точно. Точку, к которой юнита три секунды не пускают свои,
//! снимает `blocked_stop.rs`.
//!
//! Центр юнита не въезжает в клетку стены ни по курсу, ни прямо по пути:
//! такой шаг отменяется. Если прямую до точки закрыл угол, обход
//! запрашивает `lost_point.rs`. Корпус на повороте может зайти в стену
//! на часть шага: в том же тике его выталкивает `collision.rs`.
//!
//! Соседа на пути юнит объезжает: куда отвернуть, решает `avoidance.rs`,
//! здесь поворот только применяется, а если он ведёт в стену,
//! отбрасывается: юнит едет прямо по пути. После движения пересекающихся
//! юнитов расталкивает `collision.rs`.
//!
//! У юнита есть курс и текущая скорость. Каждый тик курс доворачивается
//! к нужному направлению (`turning.rs`), скорость растёт на разгон вида
//! (`unit_stats.rs`), и юнит делает шаг по курсу. Юнит, которому надо
//! повернуть больше чем на 45°, сначала встаёт и разворачивается
//! на месте: иначе точка внутри круга его разворота была бы недостижима,
//! он кружил бы вокруг неё. Пехота поворачивает и разгоняется мгновенно,
//! для неё всё это сводится к прежнему «шаг по прямой к точке».
//!
//! Танк без гусеницы стоит и не поворачивает, но путь хранит: после
//! ремонта он едет дальше. Без двигателя он едет втрое медленнее
//! (`modules.rs`).
//!
//! Два решения, которые важны для детерминизма и для реплеев:
//! - Направление считается заново каждый тик от текущей позиции. Ошибка
//!   округления одного шага не накапливается: следующий шаг снова
//!   нацелен точно в точку пути.
//! - Когда до точки остаётся не больше одного шага, юнит не «доезжает
//!   остаток», а встаёт ровно в неё. Позиция после прибытия совпадает
//!   с целью бит в бит, и юнит не дрожит вокруг точки.

use crate::avoidance::{slot_of, steered_directions};
use crate::fixed::Fixed;
use crate::map::Map;
use crate::modules::speed_limit;
use crate::spatial_grid::SpatialGrid;
use crate::turning::{is_on_course, turn_towards};
use crate::unit::{AttackReason, UNIT_RADIUS, Unit, UnitId, UnitState};
use crate::unit_stats::UnitStats;
use crate::vec2::Vec2Fixed;
use crate::wall_push::{body_fits, wall_overlap};
use crate::wide_way::is_wide_way_clear;
use crate::world::World;

/// Сколько единиц мира за тик проезжает юнит с образцовыми параметрами
/// (`unit_stats.rs`), пехотинец и машина одинаково: 1/4 это 7,5 единицы
/// в секунду. Нужна тестам; само движение берёт скорость из мира.
///
/// Это функция, а не константа: `Fixed::from_ratio` нельзя вызвать
/// при объявлении `const`.
pub fn unit_speed_per_tick() -> Fixed {
    Fixed::from_ratio(1, 4)
}

/// Ближе этого расстояния до точки пути юнит считается приехавшим
/// при любой скорости и любом курсе: 1/1024 единицы мира. Намного меньше
/// шага любого юнита, намного больше точности `Fixed`.
pub fn arrival_gap() -> Fixed {
    Fixed::from_ratio(1, 1024)
}

/// Ближе какого расстояния к стенам не должна проходить прямая
/// к следующей точке, чтобы прежнюю можно было снять: половина радиуса.
///
/// Обе крайности хуже. Тонкая прямая (ноль) пускает юнита туда, где
/// корпус не проходит, и одиночный юнит иногда упирается в угол навсегда.
/// Целый радиус закрывается от сдвига на сантиметры, и точка, мимо
/// которой юнита столкнули, не снимается. Половина подобрана замером.
///
/// С тем же зазором обмен местами (`place_swap.rs`) проверяет, что юниту
/// виден чужой путь.
pub fn skip_clearance() -> Fixed {
    UNIT_RADIUS / Fixed::from_int(2)
}

/// Система: двигает по пути каждый юнит, у которого он есть.
/// В `World::step()` идёт после команд и запросов пути.
///
/// Возвращает тех, кто в этом тике доехал по приказу до конца пути,
/// по порядку номеров: отряды среди них ищут укрытие (`take_cover.rs`).
///
/// `grid` должна быть построена из нынешних позиций юнитов: в `step()`
/// она строится строкой выше, между ними мир не меняется.
pub fn move_units(world: &mut World, grid: &SpatialGrid) -> Vec<UnitId> {
    // `world.map` и `world.units` это разные поля, поэтому карту можно
    // читать, пока юниты меняются.
    let map = &world.map;
    let game_data = &world.game_data;

    // Проход 1: пройденные повороты снимаются с пути. Раньше избегания,
    // чтобы и оно, и сам шаг видели в этом тике одну и ту же цель.
    for unit in world.units.iter_mut() {
        skip_visible_points(map, unit);
    }

    // Проход 2: только чтение. Кому и куда отвернуть от соседа, решается
    // по позициям начала тика для всех юнитов разом. Если бы юнит решал
    // это прямо перед своим шагом, он видел бы часть соседей уже
    // сдвинутыми, и результат зависел бы от порядка обхода.
    let steered = steered_directions(&world.units, grid);

    // Проход 3: каждый юнит делает свой шаг.
    let mut arrived = Vec::new();
    for unit in world.units.iter_mut() {
        let was_on_the_way = is_driving_by_order(unit);
        let steered_direction = steered[slot_of(unit)];
        let stats = UnitStats {
            max_speed: speed_limit(&unit.modules, game_data.unit_stats(unit.kind).max_speed),
            ..*game_data.unit_stats(unit.kind)
        };
        move_unit(map, unit, &stats, steered_direction);
        if was_on_the_way && unit.path.is_empty() {
            arrived.push(unit.id);
        }
    }
    arrived
}

/// Едет ли юнит к точке приказа: путь есть, и это не погоня, не возврат
/// на пост и не переход в укрытие.
fn is_driving_by_order(unit: &Unit) -> bool {
    match unit.state {
        UnitState::Moving | UnitState::AttackMoving => !unit.path.is_empty(),
        UnitState::Standing { .. }
        | UnitState::Returning { .. }
        | UnitState::TakingCover { .. }
        | UnitState::Attacking { .. } => false,
    }
}

/// Снимает с пути промежуточные точки, которые юниту уже не нужны:
/// первая уходит, если прямая от юнита ко второй не подходит к стенам
/// ближе `skip_clearance`, и так далее. Последняя точка это место юнита,
/// она остаётся всегда.
fn skip_visible_points(map: &Map, unit: &mut Unit) {
    while unit.path.len() >= 2
        && is_wide_way_clear(map, unit.position, unit.path[1], skip_clearance())
    {
        unit.path.remove(0);
    }
}

/// Шаг одного юнита за тик: доворот курса, разгон, движение.
/// `stats` это параметры его вида с поправкой на выбитый двигатель.
/// `steered_direction` это решение избегания: куда отвернуть от соседа,
/// или `None`, если объезжать некого.
fn move_unit(map: &Map, unit: &mut Unit, stats: &UnitStats, steered_direction: Option<Vec2Fixed>) {
    if !unit.can_drive() {
        unit.speed = Fixed::ZERO;
        return;
    }

    // Цель шага это первая точка пути. `first` даёт ссылку на неё
    // или `None`, если список пуст.
    let target = match unit.path.first() {
        Some(target) => *target,
        None => {
            // Пути нет: юнит стоит. Скорость сбрасывается и у того,
            // чей путь отменил новый приказ посреди дороги.
            unit.speed = Fixed::ZERO;
            return;
        }
    };

    let to_target = target - unit.position;
    let distance = to_target.length();

    // Юнит уже стоит в точке пути или в волоске от неё: точка снимается
    // сразу. У такого короткого вектора нет годного направления:
    // `normalize` делит его на длину в несколько долей `Fixed`,
    // и результат выходит грубым, заметно не единичной длины. Курс
    // по нему считать нельзя.
    if distance <= arrival_gap() {
        arrive(unit, target);
        return;
    }

    // Прямое направление к точке пути, длины 1.
    let straight = match to_target.normalize() {
        Some(straight) => straight,
        None => panic!("move_units: a vector longer than the arrival gap has no direction"),
    };

    // 1. Куда юнит хочет ехать: в объезд соседа или прямо по пути.
    // Избегание стен не видит, поэтому объезд, ведущий в стену, здесь
    // отбрасывается. Если бы курс доворачивался к нему, шаг упёрся бы
    // в стену, проверка 6 вернула бы курс назад, и машина качалась бы
    // на месте вечно. Проба на полный шаг, а не на нынешнюю скорость:
    // шаг стоящей машины так мал, что стены рядом не заметил бы.
    let desired = match steered_direction {
        Some(direction) => {
            let probe = unit.position + direction.scale(stats.max_speed);
            if step_enters_wall(map, unit.position, probe)
                || step_pushes_body_into_wall(map, unit.position, probe)
            {
                straight
            } else {
                direction
            }
        }
        None => straight,
    };

    // 2. Курс доворачивается к желаемому направлению. У пехоты он
    // становится равен ему сразу.
    unit.heading = turn_towards(unit.heading, desired, stats.turning);

    // 3. На курсе юнит разгоняется; вне курса (техника, которой надо
    // повернуть больше чем на 45°) стоит и разворачивается на месте.
    // Остановка мгновенная: торможения пока нет.
    if !is_on_course(unit.heading, desired) {
        unit.speed = Fixed::ZERO;
        return;
    }
    unit.speed = unit.speed + stats.acceleration;
    if unit.speed > stats.max_speed {
        unit.speed = stats.max_speed;
    }

    // 4. До точки не больше одного шага: встаём точно в неё и убираем
    // её из пути. Со следующего тика юнит идёт к следующей точке,
    // а если точек не осталось, стоит. Остаток шага на повороте
    // не переносится на следующий отрезок: так проще, а теряется
    // меньше одного шага на поворот.
    // Правило прибытия старше избегания: в шаге от точки юнит встаёт
    // в неё, куда бы он ни отворачивал.
    if distance <= unit.speed {
        arrive(unit, target);
        return;
    }

    // 5. Шаг по курсу.
    let mut step = step_along(unit.heading, straight, to_target, distance, unit.speed);

    // 6. Стена. Путь проложен в обход стен, а курс про стены не знает:
    // он может ещё не довернуться к желаемому направлению. Если
    // шаг по такому курсу ведёт в стену, юнит в этом тике доворачивает
    // к прямому направлению; довернулся: едет прямо по пути, нет: стоит.
    // Прямой шаг тоже может вести в стену: путь выдан в этом тике,
    // а юнита за время поиска столкнули за угол. Тогда он стоит,
    // а следующий тик запросит обход (`lost_point.rs`).
    if step_enters_wall(map, unit.position, unit.position + step) {
        unit.heading = turn_towards(unit.heading, straight, stats.turning);
        if unit.heading != straight {
            unit.speed = Fixed::ZERO;
            return;
        }
        step = step_along(unit.heading, straight, to_target, distance, unit.speed);
        if step_enters_wall(map, unit.position, unit.position + step) {
            unit.speed = Fixed::ZERO;
            return;
        }
    }

    unit.position = unit.position + step;
}

/// Юнит встаёт ровно в точку пути `target` и снимает её с пути.
/// Позиция после прибытия совпадает с точкой бит в бит.
fn arrive(unit: &mut Unit, target: Vec2Fixed) {
    unit.position = target;
    // `remove(0)` убирает первый элемент и сдвигает остальные.
    // Точек в пути единицы, сдвиг ничего не стоит.
    unit.path.remove(0);
    if unit.path.is_empty() {
        // Это была конечная точка: юнит стоит, и теперь его место здесь.
        unit.speed = Fixed::ZERO;
        // `take` забирает цель и оставляет на её месте `None`: стоящему
        // она не положена.
        let passing_target = unit.passing_target.take();
        match unit.state {
            UnitState::Standing { .. }
            | UnitState::Moving
            | UnitState::Returning { .. }
            | UnitState::TakingCover { .. }
            | UnitState::AttackMoving => {
                unit.state = match passing_target {
                    // Стрелял на ходу: продолжает с нового поста, не ждёт
                    // обдумывания. Иначе башня отвернулась бы на треть секунды.
                    Some(enemy) => UnitState::Attacking {
                        target: enemy,
                        reason: AttackReason::OnGuard { post: target },
                    },
                    None => UnitState::Standing { post: target },
                };
            }
            // Доехал туда, где цель была: где она теперь, посмотрит
            // `attack.rs` в следующем тике.
            UnitState::Attacking { .. } => {}
        }
    }
}

/// Шаг длины `speed` по курсу `heading`.
///
/// `straight` это направление к точке пути, `to_target` и `distance`
/// вектор до неё и его длина.
fn step_along(
    heading: Vec2Fixed,
    straight: Vec2Fixed,
    to_target: Vec2Fixed,
    distance: Fixed,
    speed: Fixed,
) -> Vec2Fixed {
    if heading == straight {
        // Курс смотрит ровно в точку пути. Шаг это вектор к ней,
        // укороченный до длины `speed`: `to_target * speed / distance`.
        // Сначала умножение, потом деление: так теряется меньше
        // точности, чем в `heading * speed`. Оба действия округляют
        // к нулю, поэтому шаг не длиннее `speed` и перелететь точку
        // нельзя. Это формула шага со времён шага 2.8: пехота без помех
        // едет по ней бит в бит как раньше.
        Vec2Fixed::new(
            to_target.x * speed / distance,
            to_target.y * speed / distance,
        )
    } else {
        // Курс смотрит мимо точки: в объезд или в довороте.
        heading.scale(speed)
    }
}

/// Загоняет ли шаг из `from` в `to` корпус в стену глубже, чем он
/// в ней уже сидит. Юниту, прижатому к стене, ехать вдоль неё
/// и прочь можно.
fn step_pushes_body_into_wall(map: &Map, from: Vec2Fixed, to: Vec2Fixed) -> bool {
    !body_fits(map, to, UNIT_RADIUS)
        && wall_overlap(map, to, UNIT_RADIUS) > wall_overlap(map, from, UNIT_RADIUS)
}

/// Ведёт ли шаг из точки `from` в точку `to` из проходимой клетки
/// в непроходимую. То же правило, что у толчка в `collision.rs`
/// (`push_is_blocked`); это второе применение, общая функция появится
/// на третьем.
fn step_enters_wall(map: &Map, from: Vec2Fixed, to: Vec2Fixed) -> bool {
    let to_cell = match map.cell_at(to) {
        Some(cell) => cell,
        // Вне карты препятствий нет (временное правило из шага 4.9).
        None => return false,
    };
    if map.is_passable(to_cell) {
        return false;
    }
    // Юнит, уже стоящий в стене, из неё выезжает (решение № 39).
    match map.cell_at(from) {
        Some(from_cell) => map.is_passable(from_cell),
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Command;
    use crate::map::{CellCoord, Map};
    use crate::map_text::parse_map;
    use crate::test_maps::{map_from, random_map};
    use crate::unit::{UNIT_RADIUS, Unit, UnitId};
    use crate::unit_path::path_for_unit;
    use crate::wall_push::push_out_of_walls;
    use proptest::prelude::*;

    /// Приказывает юниту идти в точку; приказ сработает в ближайшем шаге.
    fn order_move(world: &mut World, unit: UnitId, target: Vec2Fixed) {
        world.schedule_command(world.tick, Command::MoveTo { unit, target });
    }

    /// Копия юнита: чтобы сравнивать его состояние до и после шага.
    fn unit(world: &World, id: UnitId) -> Unit {
        // `clone` здесь нужен по смыслу: тест сравнивает снимок юнита
        // до шага с юнитом после шага.
        world.units.get(id).expect("юнит никто не удалял").clone()
    }

    /// Расстояние от юнита до точки.
    fn distance_to(world: &World, id: UnitId, point: Vec2Fixed) -> Fixed {
        (point - unit(world, id).position).length()
    }

    #[test]
    fn unit_without_target_stays() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::from_ints(3, 4));
        let before = unit(&world, id);

        for _ in 0..10 {
            world.step();
        }

        assert_eq!(unit(&world, id), before);
    }

    #[test]
    fn unit_moves_along_the_axis_and_stops_at_the_target() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        let target = Vec2Fixed::from_ints(10, 0);
        order_move(&mut world, id, target);

        // Первый шаг делается в том же тике, в котором применена команда.
        world.step();
        let quarter = Fixed::from_ratio(1, 4);
        assert_eq!(
            unit(&world, id).position,
            Vec2Fixed::new(quarter, Fixed::ZERO)
        );

        // 10 единиц по 1/4 за тик это 40 шагов. После 39 юнит в одном
        // шаге от цели и ещё едет.
        for _ in 1..39 {
            world.step();
        }
        let almost = Vec2Fixed::new(Fixed::from_ratio(39, 4), Fixed::ZERO);
        assert_eq!(unit(&world, id).position, almost);
        assert_eq!(unit(&world, id).destination(), Some(target));

        // Сороковой шаг: юнит точно в цели, цель сброшена.
        world.step();
        assert_eq!(unit(&world, id).position, target);
        assert_eq!(unit(&world, id).destination(), None);
    }

    #[test]
    fn unit_stays_at_the_target_after_arrival() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        order_move(&mut world, id, Vec2Fixed::from_ints(1, 0));
        for _ in 0..4 {
            world.step();
        }
        let arrived = unit(&world, id);
        assert_eq!(arrived.position, Vec2Fixed::from_ints(1, 0));
        assert_eq!(arrived.destination(), None);

        for _ in 0..10 {
            world.step();
            assert_eq!(unit(&world, id), arrived);
        }
    }

    #[test]
    fn unit_moves_diagonally_straight_to_the_target() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        // Треугольник 3-4-5: до цели ровно 50 единиц, это 200 шагов.
        let target = Vec2Fixed::from_ints(30, 40);
        order_move(&mut world, id, target);

        let speed = unit_speed_per_tick();
        let mut steps = 0;
        loop {
            let position_before = unit(&world, id).position;
            let distance_before = distance_to(&world, id, target);

            world.step();
            steps += 1;

            // Шаг не длиннее скорости, и каждый шаг приближает к цели.
            let step_length = (unit(&world, id).position - position_before).length();
            assert!(step_length <= speed);
            assert!(distance_to(&world, id, target) < distance_before);
            assert!(steps <= 201, "юнит не доехал за 201 шаг");

            // Цель сброшена: юнит приехал.
            if unit(&world, id).path.is_empty() {
                break;
            }
        }

        // Шаги из-за округления чуть короче скорости, поэтому на дорогу
        // может уйти один лишний тик.
        assert!(steps == 200 || steps == 201, "шагов: {steps}");
        assert_eq!(unit(&world, id).position, target);
    }

    #[test]
    fn movement_is_symmetric_for_opposite_directions() {
        // Округление к нулю не должно делать движение «влево вниз»
        // иным, чем «вправо вверх».
        let mut positive = World::new(0, Map::new(8, 8));
        let positive_id = positive.units.spawn(Vec2Fixed::ZERO);
        order_move(&mut positive, positive_id, Vec2Fixed::from_ints(10, 10));

        let mut negative = World::new(0, Map::new(8, 8));
        let negative_id = negative.units.spawn(Vec2Fixed::ZERO);
        order_move(&mut negative, negative_id, Vec2Fixed::from_ints(-10, -10));

        for _ in 0..100 {
            positive.step();
            negative.step();
            assert_eq!(
                unit(&negative, negative_id).position,
                -unit(&positive, positive_id).position
            );
        }

        assert_eq!(
            unit(&negative, negative_id).position,
            Vec2Fixed::from_ints(-10, -10)
        );
        assert_eq!(unit(&negative, negative_id).destination(), None);
    }

    #[test]
    fn target_closer_than_one_step_is_reached_in_one_step() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        let target = Vec2Fixed::new(Fixed::from_ratio(1, 10), Fixed::ZERO);
        order_move(&mut world, id, target);

        world.step();

        assert_eq!(unit(&world, id).position, target);
        assert_eq!(unit(&world, id).destination(), None);
    }

    #[test]
    fn target_equal_to_position_is_reached_in_one_step() {
        let mut world = World::new(0, Map::new(8, 8));
        let start = Vec2Fixed::from_ints(3, 4);
        let id = world.units.spawn(start);
        order_move(&mut world, id, start);

        world.step();

        assert_eq!(unit(&world, id).position, start);
        assert_eq!(unit(&world, id).destination(), None);
    }

    #[test]
    fn new_command_on_the_way_turns_the_unit() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        order_move(&mut world, id, Vec2Fixed::from_ints(10, 0));
        for _ in 0..4 {
            world.step();
        }
        assert_eq!(unit(&world, id).position, Vec2Fixed::from_ints(1, 0));

        // Новая цель прямо «вверх» от текущей позиции: первый же шаг
        // идёт к ней, по X юнит больше не движется.
        let new_target = Vec2Fixed::from_ints(1, 5);
        order_move(&mut world, id, new_target);
        world.step();
        assert_eq!(
            unit(&world, id).position,
            Vec2Fixed::new(Fixed::ONE, Fixed::from_ratio(1, 4))
        );

        for _ in 1..20 {
            world.step();
        }
        assert_eq!(unit(&world, id).position, new_target);
        assert_eq!(unit(&world, id).destination(), None);
    }

    #[test]
    fn units_move_independently() {
        let mut world = World::new(0, Map::new(8, 8));
        let right = world.units.spawn(Vec2Fixed::ZERO);
        let down = world.units.spawn(Vec2Fixed::from_ints(0, 5));
        let idle = world.units.spawn(Vec2Fixed::from_ints(7, 7));
        order_move(&mut world, right, Vec2Fixed::from_ints(10, 0));
        order_move(&mut world, down, Vec2Fixed::from_ints(0, -5));

        world.step();
        let quarter = Fixed::from_ratio(1, 4);
        assert_eq!(
            unit(&world, right).position,
            Vec2Fixed::new(quarter, Fixed::ZERO)
        );
        assert_eq!(
            unit(&world, down).position,
            Vec2Fixed::new(Fixed::ZERO, Fixed::from_ratio(19, 4))
        );
        assert_eq!(unit(&world, idle).position, Vec2Fixed::from_ints(7, 7));

        // Обоим до цели 10 единиц: приезжают одновременно.
        for _ in 1..40 {
            world.step();
        }
        assert_eq!(unit(&world, right).position, Vec2Fixed::from_ints(10, 0));
        assert_eq!(unit(&world, down).position, Vec2Fixed::from_ints(0, -5));
        assert_eq!(unit(&world, idle).position, Vec2Fixed::from_ints(7, 7));
    }

    #[test]
    fn marked_unit_with_a_target_does_not_break_the_step() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        order_move(&mut world, id, Vec2Fixed::from_ints(10, 0));
        world.units.mark_for_removal(id);

        world.step();

        assert_eq!(world.units.get(id), None);
    }

    // ---------- Движение в обход препятствий ----------

    /// Мир с картой 7 на 3 клетки (14 на 6 метров) и стеной посередине.
    /// Из клетки (2, 0) в клетку (2, 2) путь идёт в обход слева, через
    /// центры клеток (0, 0) и (0, 2): точки (1, 1) и (1, 5).
    fn world_with_a_wall() -> World {
        World::new(0, map_from(&[".......", ".####..", "......."]))
    }

    /// Стоит ли юнит в проходимой клетке карты.
    fn stands_on_passable_ground(world: &World, id: UnitId) -> bool {
        match world.map.cell_at(unit(world, id).position) {
            Some(cell) => world.map.is_passable(cell),
            None => false,
        }
    }

    #[test]
    fn unit_goes_around_a_wall_and_never_enters_it() {
        let mut world = world_with_a_wall();
        let id = world.units.spawn(Vec2Fixed::from_ints(5, 1));
        let target = Vec2Fixed::from_ints(5, 5);
        order_move(&mut world, id, target);

        // Через сами точки поворота вышло бы три отрезка по 4 метра,
        // 48 шагов. Юнит срезает повороты, поэтому это верхняя граница.
        for step in 1..=48 {
            world.step();
            assert!(
                stands_on_passable_ground(&world, id),
                "шаг {step}: юнит в стене или вне карты, {:?}",
                unit(&world, id).position
            );
        }

        assert_eq!(unit(&world, id).position, target);
        assert!(unit(&world, id).path.is_empty());
    }

    #[test]
    fn turning_point_is_skipped_as_soon_as_the_next_one_is_visible() {
        let mut world = world_with_a_wall();
        let id = world.units.spawn(Vec2Fixed::from_ints(5, 1));
        let target = Vec2Fixed::from_ints(5, 5);
        order_move(&mut world, id, target);

        let first_turn = Vec2Fixed::from_ints(1, 1);
        let second_turn = Vec2Fixed::from_ints(1, 5);

        // Юнит едет влево вдоль y = 1. Левый нижний угол стены это
        // (2, 2). Прямая из (x, 1) в (1, 5) проходит от него дальше 1/2
        // при x = 1,5 (0,62), а при x = 1,75 ближе (0,43). После
        // 14 шагов x = 1,5, а в начале каждого из них было больше:
        // первая точка ещё в пути.
        for _ in 0..14 {
            world.step();
            assert_eq!(unit(&world, id).path, vec![first_turn, second_turn, target]);
        }
        assert_eq!(
            unit(&world, id).position,
            Vec2Fixed::new(Fixed::from_ratio(3, 2), Fixed::ONE)
        );

        // Пятнадцатый шаг: точка снята, юнит уже едет ко второй, вверх.
        // До первой точки он не доехал.
        world.step();
        assert_eq!(unit(&world, id).path, vec![second_turn, target]);
        assert!(unit(&world, id).position.y > Fixed::ONE);
        assert!(unit(&world, id).position.x > Fixed::ONE);
    }

    #[test]
    fn unit_pushed_past_a_turning_point_does_not_go_back() {
        let mut world = world_with_a_wall();
        // Соседи столкнули юнит за угол: первая точка (1, 1) позади,
        // вторая (1, 5) видна, цель за стеной ещё не видна.
        let start = Vec2Fixed::new(Fixed::from_ratio(3, 2), Fixed::from_ratio(5, 2));
        let id = world.units.spawn(start);
        let second_turn = Vec2Fixed::from_ints(1, 5);
        let target = Vec2Fixed::from_ints(5, 5);
        world
            .units
            .get_mut(id)
            .expect("юнит создан")
            .drive_along(vec![Vec2Fixed::from_ints(1, 1), second_turn, target]);

        world.step();

        assert_eq!(unit(&world, id).path, vec![second_turn, target]);
        assert!(unit(&world, id).position.y > start.y);
    }

    #[test]
    fn all_visible_points_are_skipped_in_one_tick_except_the_last() {
        // Ровная карта: последняя точка видна сразу.
        let mut world = World::new(0, Map::new(16, 16));
        let id = world.units.spawn(Vec2Fixed::from_ints(5, 5));
        let last = Vec2Fixed::from_ints(9, 5);
        world
            .units
            .get_mut(id)
            .expect("юнит создан")
            .drive_along(vec![
                Vec2Fixed::from_ints(5, 9),
                Vec2Fixed::from_ints(9, 9),
                last,
            ]);

        world.step();
        assert_eq!(unit(&world, id).path, vec![last]);
        assert_eq!(
            unit(&world, id).position,
            Vec2Fixed::new(Fixed::from_ratio(21, 4), Fixed::from_int(5))
        );

        // Последняя точка не снимается издалека: юнит встаёт ровно в неё.
        for _ in 1..16 {
            assert_eq!(unit(&world, id).path, vec![last]);
            world.step();
        }
        assert_eq!(unit(&world, id).position, last);
        assert!(unit(&world, id).path.is_empty());
    }

    #[test]
    fn new_order_on_the_way_replaces_the_whole_path() {
        let mut world = world_with_a_wall();
        let id = world.units.spawn(Vec2Fixed::from_ints(5, 1));
        order_move(&mut world, id, Vec2Fixed::from_ints(5, 5));
        for _ in 0..8 {
            world.step();
        }
        assert_eq!(unit(&world, id).position, Vec2Fixed::from_ints(3, 1));
        assert_eq!(unit(&world, id).path.len(), 3);

        // Новая цель в том же ряду, стена не мешает: в пути одна точка.
        let new_target = Vec2Fixed::from_ints(9, 1);
        order_move(&mut world, id, new_target);
        world.step();
        assert_eq!(unit(&world, id).path, vec![new_target]);
        assert_eq!(
            unit(&world, id).position,
            Vec2Fixed::new(Fixed::from_ratio(13, 4), Fixed::ONE)
        );
    }

    #[test]
    fn order_into_a_wall_stops_the_unit() {
        let mut world = world_with_a_wall();
        let id = world.units.spawn(Vec2Fixed::from_ints(5, 1));
        order_move(&mut world, id, Vec2Fixed::from_ints(5, 5));
        for _ in 0..8 {
            world.step();
        }
        let position = Vec2Fixed::from_ints(3, 1);
        assert_eq!(unit(&world, id).position, position);

        // Точка (5, 3) лежит в клетке стены. Прежний приказ отменён,
        // новый выполнить нельзя: юнит встаёт там, где был.
        order_move(&mut world, id, Vec2Fixed::from_ints(5, 3));
        for _ in 0..5 {
            world.step();
            assert_eq!(unit(&world, id).position, position);
            assert!(unit(&world, id).path.is_empty());
        }
    }

    #[test]
    fn order_to_an_unreachable_place_leaves_the_unit_standing() {
        // Комната без входа: до клетки (2, 2) не добраться.
        let map = map_from(&[".....", ".###.", ".#.#.", ".###.", "....."]);
        let mut world = World::new(0, map);
        let start = Vec2Fixed::from_ints(1, 1);
        let id = world.units.spawn(start);
        order_move(&mut world, id, Vec2Fixed::from_ints(5, 5));

        for _ in 0..5 {
            world.step();
            assert_eq!(unit(&world, id).position, start);
            assert!(unit(&world, id).path.is_empty());
        }
    }

    #[test]
    fn unit_on_the_example_map_goes_through_the_gap_in_the_wall() {
        // Тот же юнит и тот же приказ, что у юнита 0 в сценарии
        // `scenarios/on_example_map.txt`: из точки слева от стены в точку
        // справа от неё. Проход в стене это клетка (4, 3).
        let text = include_str!("../../../maps/example.txt");
        let map = parse_map(text).expect("файл карты из репозитория правильный");
        let mut world = World::new(44, map);
        let id = world.units.spawn(Vec2Fixed::from_ints(3, 9));
        let target = Vec2Fixed::from_ints(20, 9);
        order_move(&mut world, id, target);

        let mut went_through_the_gap = false;
        for step in 1..=150 {
            world.step();
            assert!(
                stands_on_passable_ground(&world, id),
                "шаг {step}: юнит в стене или вне карты, {:?}",
                unit(&world, id).position
            );
            if world.map.cell_at(unit(&world, id).position) == Some(CellCoord { x: 4, y: 3 }) {
                went_through_the_gap = true;
            }
        }

        assert!(went_through_the_gap);
        assert_eq!(unit(&world, id).position, target);
        assert!(unit(&world, id).path.is_empty());
    }

    proptest! {
        /// На случайной карте юнит либо приезжает точно в цель за время,
        /// которое следует из длины пути, либо, если пути нет, стоит.
        #[test]
        fn unit_arrives_or_stays_on_random_maps(
            size_x in 1u32..=12,
            size_y in 1u32..=12,
            walls in prop::collection::vec(0u8..10, 144),
            start_x in 0u32..12,
            start_y in 0u32..12,
            // Цель в половинах метра: не только центры клеток.
            target_x in 0i32..48,
            target_y in 0i32..48,
        ) {
            let map = random_map(size_x, size_y, &walls);
            // Остаток от деления кладёт клетку и точку внутрь карты.
            let start_cell = CellCoord { x: start_x % size_x, y: start_y % size_y };
            let start = map.cell_center(start_cell);
            let target = Vec2Fixed::new(
                Fixed::from_ratio(target_x % (4 * size_x as i32), 2),
                Fixed::from_ratio(target_y % (4 * size_y as i32), 2),
            );
            // Точка приказа отодвигается от стен на радиус.
            let target = push_out_of_walls(&map, target, UNIT_RADIUS);
            let expected_path = path_for_unit(&map, start, target);

            let mut world = World::new(0, map);
            let id = world.units.spawn(start);
            order_move(&mut world, id, target);

            match expected_path {
                Some(path) => {
                    // На каждый отрезок пути: его длина, делённая
                    // на скорость, и два тика запаса, как в тесте ниже.
                    let mut max_steps = 0;
                    let mut leg_start = start;
                    for point in &path {
                        let leg = (*point - leg_start).length();
                        max_steps += (leg / unit_speed_per_tick()).floor_to_int() + 2;
                        leg_start = *point;
                    }
                    // Из стены юнит выезжает не туда, откуда путь считался
                    // свободным для корпуса, и может проскользить по углу.
                    // Замер на 300 000 случаев: опоздание до 3 тиков.
                    if !world.map.is_passable(start_cell) {
                        max_steps += 5;
                    }
                    for _ in 0..max_steps {
                        world.step();
                    }
                    prop_assert_eq!(unit(&world, id).position, target);
                    prop_assert!(unit(&world, id).path.is_empty());
                }
                None => {
                    for _ in 0..5 {
                        world.step();
                    }
                    prop_assert_eq!(unit(&world, id).position, start);
                    prop_assert!(unit(&world, id).path.is_empty());
                }
            }
        }
    }

    proptest! {
        /// Из любой точки в любую юнит приезжает точно в цель, по пути
        /// не удаляется от неё и не тратит заметно больше времени, чем
        /// расстояние, делённое на скорость.
        #[test]
        fn unit_always_arrives_exactly(
            start_x in -1000i32..1000,
            start_y in -1000i32..1000,
            target_x in -1000i32..1000,
            target_y in -1000i32..1000,
        ) {
            let mut world = World::new(0, Map::new(8, 8));
            let id = world.units.spawn(Vec2Fixed::from_ints(start_x, start_y));
            let target = Vec2Fixed::from_ints(target_x, target_y);
            order_move(&mut world, id, target);

            // Два тика запаса: один на неполный последний шаг, один
            // на шаги, укороченные округлением.
            let distance = distance_to(&world, id, target);
            let max_steps = (distance / unit_speed_per_tick()).floor_to_int() + 2;

            let mut previous_distance = distance;
            for _ in 0..max_steps {
                world.step();
                let current_distance = distance_to(&world, id, target);
                prop_assert!(current_distance <= previous_distance);
                previous_distance = current_distance;
            }

            prop_assert_eq!(unit(&world, id).position, target);
            prop_assert_eq!(unit(&world, id).destination(), None);
        }
    }

    // Ниже тесты техники: она разгоняется и поворачивает постепенно.
    // Пехоту проверяют тесты выше: для неё ничего не изменилось.

    use crate::unit::UnitKind;
    use crate::unit_stats::reference_stats;

    /// Мир на ровной карте с одной единицей техники в точке (20, 20).
    /// Курс нового юнита (1, 0): он смотрит на восток.
    fn world_with_vehicle() -> (World, UnitId) {
        let mut world = World::new(0, Map::new(64, 64));
        let id = world
            .units
            .spawn_kind(Vec2Fixed::from_ints(20, 20), UnitKind::Vehicle);
        (world, id)
    }

    /// Шагает, пока юнит не приедет; отдаёт число шагов.
    fn steps_until_arrival(world: &mut World, id: UnitId, limit: u32) -> u32 {
        // Первый шаг делается всегда: приказ, отданный перед вызовом,
        // применит только он, а до него путь у юнита ещё пуст.
        let mut steps = 0;
        loop {
            world.step();
            steps += 1;
            assert!(steps <= limit, "юнит не доехал за {limit} шагов");
            if unit(world, id).path.is_empty() && world.path_queue.is_empty() {
                return steps;
            }
        }
    }

    #[test]
    fn new_unit_is_infantry_facing_east_and_standing() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::from_ints(3, 4));
        let created = unit(&world, id);
        assert_eq!(created.kind, UnitKind::Infantry);
        assert_eq!(created.heading, Vec2Fixed::from_ints(1, 0));
        assert_eq!(created.speed, Fixed::ZERO);

        let vehicle = world
            .units
            .spawn_kind(Vec2Fixed::from_ints(5, 4), UnitKind::Vehicle);
        assert_eq!(unit(&world, vehicle).kind, UnitKind::Vehicle);
    }

    #[test]
    fn infantry_moves_at_full_speed_faces_its_way_and_stops_with_zero_speed() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        order_move(&mut world, id, Vec2Fixed::from_ints(0, 10));

        world.step();
        let moving = unit(&world, id);
        assert_eq!(moving.speed, unit_speed_per_tick());
        // Курс сразу смотрит на цель, хотя юнит был создан лицом на восток.
        assert_eq!(moving.heading, Vec2Fixed::from_ints(0, 1));

        steps_until_arrival(&mut world, id, 100);
        let arrived = unit(&world, id);
        assert_eq!(arrived.speed, Fixed::ZERO);
        assert_eq!(arrived.heading, Vec2Fixed::from_ints(0, 1));
    }

    #[test]
    fn vehicle_accelerates_along_its_heading_up_to_full_speed() {
        let (mut world, id) = world_with_vehicle();
        let target = Vec2Fixed::from_ints(50, 20);
        order_move(&mut world, id, target);
        let stats = reference_stats(UnitKind::Vehicle);

        // Каждый тик скорость растёт на разгон, шаг равен скорости.
        let mut expected_speed = Fixed::ZERO;
        let mut expected_x = Fixed::from_int(20);
        for _ in 0..40 {
            world.step();
            expected_speed = expected_speed + stats.acceleration;
            if expected_speed > stats.max_speed {
                expected_speed = stats.max_speed;
            }
            expected_x = expected_x + expected_speed;

            let moving = unit(&world, id);
            assert_eq!(moving.speed, expected_speed);
            assert_eq!(moving.heading, Vec2Fixed::from_ints(1, 0));
            // Шаг округляется к нулю, поэтому позиция может отстать
            // от суммы скоростей на считаные доли `Fixed`.
            assert_eq!(moving.position.y, Fixed::from_int(20));
            let lag = expected_x - moving.position.x;
            assert!(lag >= Fixed::ZERO && lag < Fixed::from_ratio(1, 1_000_000));
        }
        // За 40 тиков разгон окончен.
        assert_eq!(expected_speed, stats.max_speed);

        steps_until_arrival(&mut world, id, 200);
        let arrived = unit(&world, id);
        assert_eq!(arrived.position, target);
        assert_eq!(arrived.speed, Fixed::ZERO);
    }

    #[test]
    fn vehicle_turns_on_the_spot_before_driving_to_a_target_on_its_side() {
        let (mut world, id) = world_with_vehicle();
        let start = Vec2Fixed::from_ints(20, 20);
        // Цель ровно слева (на севере): 90° от курса.
        let target = Vec2Fixed::from_ints(20, 40);
        order_move(&mut world, id, target);

        // До конуса езды (45°) 15 шагов по 3°. Первые 14 тиков юнит
        // точно стоит и только поворачивается.
        for _ in 0..14 {
            world.step();
            let turning = unit(&world, id);
            assert_eq!(turning.position, start);
            assert_eq!(turning.speed, Fixed::ZERO);
        }
        assert!(unit(&world, id).heading.y > Fixed::ZERO);

        // К тику 17 он уже тронулся.
        for _ in 14..17 {
            world.step();
        }
        assert_ne!(unit(&world, id).position, start);

        steps_until_arrival(&mut world, id, 300);
        let arrived = unit(&world, id);
        assert_eq!(arrived.position, target);
        // Курс почти на север, но не ровно: доворачивая от 45° до 90°,
        // юнит уже ехал и сместился вбок, к точке он подошёл под углом.
        assert!(arrived.heading.y > Fixed::from_ratio(99, 100));
    }

    #[test]
    fn vehicle_turns_around_to_reach_a_target_behind_it() {
        let (mut world, id) = world_with_vehicle();
        let target = Vec2Fixed::from_ints(5, 20);
        order_move(&mut world, id, target);

        steps_until_arrival(&mut world, id, 300);

        let arrived = unit(&world, id);
        assert_eq!(arrived.position, target);
        // Почти на запад (см. тест выше про боковое смещение).
        assert!(arrived.heading.x < -Fixed::from_ratio(99, 100));
    }

    #[test]
    fn vehicle_stops_at_a_sharp_corner_of_its_path_and_turns() {
        let (mut world, id) = world_with_vehicle();
        // Путь записан напрямую: на восток и под прямым углом на север.
        let corner = Vec2Fixed::from_ints(40, 20);
        let end = Vec2Fixed::from_ints(40, 40);
        world
            .units
            .get_mut(id)
            .expect("юнит создан")
            .drive_along(vec![corner, end]);
        // Стена внутри угла: x от 20 до 38, y от 22 до 40. Без неё конец
        // пути был бы виден сразу, и угол юнит срезал бы.
        for y in 11..20 {
            for x in 10..19 {
                world.map.set_passable(CellCoord { x, y }, false);
            }
        }

        // До угла юнит доезжает на полной скорости.
        while unit(&world, id).path.len() == 2 {
            assert!(unit(&world, id).position.x < corner.x);
            world.step();
        }

        // Конец пути стал виден у самого угла, до него почти 90°:
        // в том же тике юнит встал и дальше поворачивается на месте.
        let turning = unit(&world, id);
        assert!(turning.position.x > Fixed::from_int(37));
        assert_eq!(turning.position.y, corner.y);
        assert_eq!(turning.speed, Fixed::ZERO);
        world.step();
        assert_eq!(unit(&world, id).position, turning.position);
        assert_eq!(unit(&world, id).speed, Fixed::ZERO);

        let mut steps = 0;
        while !unit(&world, id).path.is_empty() {
            world.step();
            steps += 1;
            assert!(steps <= 300, "юнит не доехал за 300 шагов");
            assert!(stands_on_passable_ground(&world, id), "техника в стене");
        }
        assert_eq!(unit(&world, id).position, end);
    }

    #[test]
    fn vehicle_with_a_cancelled_path_loses_its_speed() {
        let (mut world, id) = world_with_vehicle();
        order_move(&mut world, id, Vec2Fixed::from_ints(50, 20));
        for _ in 0..40 {
            world.step();
        }
        assert_eq!(
            unit(&world, id).speed,
            reference_stats(UnitKind::Vehicle).max_speed
        );

        // Путь пропал посреди дороги (так делает новый приказ, пока его
        // путь не найден): юнит стоит, скорость сброшена.
        let vehicle = world.units.get_mut(id).expect("юнит создан");
        vehicle.path.clear();
        vehicle.state = UnitState::Standing {
            post: vehicle.position,
        };
        world.step();
        assert_eq!(unit(&world, id).speed, Fixed::ZERO);
    }

    #[test]
    fn turning_vehicle_does_not_drive_into_a_wall() {
        // Стена это нижний ряд клеток (y от 0 до 2). Техника стоит над
        // ней и смотрит на юго-восток, в стену; цель на востоке. Угол
        // до цели 30°: юнит на курсе и поехал бы по курсу в стену.
        let mut map = Map::new(32, 8);
        for x in 0..32 {
            map.set_passable(CellCoord { x, y: 0 }, false);
        }
        let mut world = World::new(0, map);
        let height = Fixed::from_int(3);
        let id = world.units.spawn_kind(
            Vec2Fixed::new(Fixed::from_int(10), height),
            UnitKind::Vehicle,
        );
        {
            let vehicle = world.units.get_mut(id).expect("юнит создан");
            vehicle.heading = Vec2Fixed::from_ints(26, -15)
                .normalize()
                .expect("вектор не нулевой");
            vehicle.drive_along(vec![Vec2Fixed::new(Fixed::from_int(40), height)]);
        }

        for _ in 0..300 {
            world.step();
            let cell = world
                .map
                .cell_at(unit(&world, id).position)
                .expect("юнит на карте");
            assert!(world.map.is_passable(cell), "техника въехала в стену");
        }
        assert!(unit(&world, id).path.is_empty());
    }

    /// Стена в нижнем ряду клеток (y от 0 до 2). Над ней машина едет
    /// в +x, в трёх единицах впереди стоит другая. `height` это высота
    /// обеих над стеной, `blocker_shift` сдвиг стоящей по y.
    fn vehicle_along_a_wall(height: Fixed, blocker_shift: Fixed) -> (World, UnitId) {
        let mut map = Map::new(32, 8);
        for x in 0..32 {
            map.set_passable(CellCoord { x, y: 0 }, false);
        }
        let mut world = World::new(0, map);
        let y = Fixed::from_int(2) + height;
        let mover = world
            .units
            .spawn_kind(Vec2Fixed::new(Fixed::from_int(10), y), UnitKind::Vehicle);
        world.units.spawn_kind(
            Vec2Fixed::new(Fixed::from_int(13), y + blocker_shift),
            UnitKind::Vehicle,
        );
        // Путь записан напрямую: тест про шаг, а не про поиск пути.
        world
            .units
            .get_mut(mover)
            .expect("юнит создан")
            .drive_along(vec![Vec2Fixed::new(Fixed::from_int(30), y)]);
        (world, mover)
    }

    #[test]
    fn vehicle_along_a_wall_gets_past_a_standing_one() {
        // До шага 6.10 машина вечно качала курс между объездом (в стену)
        // и прямым направлением и не двигалась с места.
        // Ближе 8/8 точка пути недостижима: корпус туда не встанет.
        for eighths in [8, 9, 10, 12, 16] {
            let (mut world, mover) =
                vehicle_along_a_wall(Fixed::from_ratio(eighths, 8), Fixed::ZERO);

            // По прямой дорога занимает около 100 тиков.
            for _ in 0..300 {
                world.step();
                let cell = world
                    .map
                    .cell_at(unit(&world, mover).position)
                    .expect("юнит на карте");
                assert!(world.map.is_passable(cell), "{eighths}/8: въехал в стену");
            }

            assert!(
                unit(&world, mover).path.is_empty(),
                "{eighths}/8 от стены: застрял в {:?}",
                unit(&world, mover).position
            );
        }
    }

    #[test]
    fn vehicle_does_not_start_turning_into_a_wall() {
        // До стены 1/8, полный шаг под 45° опускается на 0,18: объезд
        // отбрасывается уже в первом тике, хотя шаг с места (1/120)
        // до стены ещё не достал бы.
        let (mut world, mover) = vehicle_along_a_wall(Fixed::from_ratio(1, 8), Fixed::ZERO);
        world.step();
        let after = unit(&world, mover);
        assert_eq!(after.heading, Vec2Fixed::from_ints(1, 0));
        assert!(after.speed > Fixed::ZERO);
    }

    #[test]
    fn vehicle_near_a_wall_still_turns_away_from_it() {
        // Стоящая чуть ниже линии, то есть справа: объезд ведёт влево,
        // прочь от стены, и остаётся в силе.
        let (mut world, mover) =
            vehicle_along_a_wall(Fixed::from_ratio(1, 2), Fixed::from_ratio(-1, 4));
        world.step();
        assert!(unit(&world, mover).heading.y > Fixed::ZERO);
    }

    /// Юнит вида `kind` под стеной из `world_with_a_wall` (она начинается
    /// на y = 2), смотрит и едет на север полным ходом, точка пути (5, 5)
    /// за стеной. Шаг делает сам `move_unit`: в `step()` юнит раньше
    /// запросил бы обход (`lost_point.rs`).
    fn step_north(kind: UnitKind, y: Fixed) -> (Unit, Unit) {
        let mut world = world_with_a_wall();
        let id = world
            .units
            .spawn_kind(Vec2Fixed::new(Fixed::from_int(5), y), kind);
        let moving = world.units.get_mut(id).expect("юнит создан");
        moving.heading = Vec2Fixed::from_ints(0, 1);
        moving.speed = reference_stats(kind).max_speed;
        moving.drive_along(vec![Vec2Fixed::from_ints(5, 5)]);
        // `clone` по смыслу: сравниваются снимки до и после шага.
        let before = moving.clone();
        move_unit(&world.map, moving, &reference_stats(kind), None);
        (before, moving.clone())
    }

    #[test]
    fn straight_step_into_a_wall_is_not_made() {
        for kind in [UnitKind::Infantry, UnitKind::Vehicle] {
            let (before, after) = step_north(kind, Fixed::from_ratio(31, 16));
            assert_eq!(after.position, before.position, "{kind:?}");
            assert_eq!(after.speed, Fixed::ZERO);
            // Путь цел: обход до точки запросит следующий тик.
            assert_eq!(after.path, before.path);
        }
    }

    #[test]
    fn unit_standing_in_a_wall_drives_out_of_it() {
        for kind in [UnitKind::Infantry, UnitKind::Vehicle] {
            let (before, after) = step_north(kind, Fixed::from_int(3));
            assert!(after.position.y > before.position.y, "{kind:?}");
        }
    }

    #[test]
    fn worlds_that_differ_only_in_kind_heading_or_speed_have_different_hashes() {
        let build = || {
            let mut world = World::new(0, Map::new(8, 8));
            let id = world.units.spawn(Vec2Fixed::from_ints(3, 4));
            (world, id)
        };
        let (base, _) = build();

        let (mut other_kind, id) = build();
        other_kind.units.get_mut(id).expect("юнит создан").kind = UnitKind::Vehicle;
        assert_ne!(other_kind.hash(), base.hash());

        let (mut other_heading, id) = build();
        other_heading
            .units
            .get_mut(id)
            .expect("юнит создан")
            .heading = Vec2Fixed::from_ints(0, 1);
        assert_ne!(other_heading.hash(), base.hash());

        let (mut other_speed, id) = build();
        other_speed.units.get_mut(id).expect("юнит создан").speed = Fixed::from_ratio(1, 8);
        assert_ne!(other_speed.hash(), base.hash());
    }

    #[test]
    #[should_panic(expected = "invariant violated: unit heading is not a unit vector")]
    fn zero_heading_fails_the_check() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::from_ints(3, 4));
        world.units.get_mut(id).expect("юнит создан").heading = Vec2Fixed::ZERO;
        world.units.check_invariants(&world.game_data);
    }

    #[test]
    #[should_panic(expected = "invariant violated: unit speed is out of range")]
    fn speed_above_the_maximum_fails_the_check() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::from_ints(3, 4));
        world.units.get_mut(id).expect("юнит создан").speed = Fixed::ONE;
        world.units.check_invariants(&world.game_data);
    }
}
