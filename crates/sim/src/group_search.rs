//! Поиск пути на группу: один поиск вместо поиска на каждого юнита.
//!
//! Замер (решение № 64 в docs/decisions.md) показал: когда группа
//! получает приказ и каждый юнит ищет путь сам, на большой карте
//! со стенами последний юнит ждёт путь десятки секунд. Почти все эти
//! поиски заливают одно и то же поле перед стеной. `GroupSearch` заливает
//! его один раз.
//!
//! Поиск идёт в обратную сторону: от клетки точки приказа наружу,
//! к юнитам. Он не останавливается на первом юните, а работает, пока
//! не раскрыты клетки всех юнитов группы. После этого путь любого юнита
//! читается по записям «откуда пришли»: от клетки юнита к цели.
//!
//! Правила шага те же, что у `PathSearch` в `pathfinding.rs`, и взяты
//! оттуда же: восемь направлений, стоимость 10 и 14, запрет срезать угол.
//! Правила симметричны (шаг туда разрешён тогда же, когда шаг обратно),
//! поэтому путь, найденный от цели к юниту, годится юниту для дороги
//! к цели и стоит столько же, сколько нашёл бы его личный поиск.
//!
//! Чтобы поиск не расползался кругом во все стороны, он тянется к группе:
//! оценка остатка пути это расстояние до прямоугольника, в который
//! вписаны клетки юнитов. Она не больше настоящего расстояния до любого
//! юнита (все они внутри прямоугольника), поэтому клетка, которую поиск
//! раскрыл, получила кратчайший путь.
//!
//! Чего поиск не умеет и отвечает «пути нет»: цель в непроходимой клетке,
//! юнит в непроходимой клетке, юнит отрезан от цели. Эти случаи умеет
//! личный поиск; кому из них отдать юнит, решает очередь путей.
//!
//! Тип чистый: мира не видит и ничего не меняет. Как и `PathSearch`, его
//! можно вести кусками, раскрывая за вызов ограниченное число клеток.
//! Очередь упорядочена той же тройкой (оценка, остаток, номер клетки),
//! так что один и тот же запрос всегда даёт одни и те же пути.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::map::{CellCoord, Map};
use crate::pathfinding::{
    DIAGONAL_COST, DIRECTIONS, NOT_REACHED, QueueEntry, STRAIGHT_COST, cell_from_number,
    cell_number, cuts_a_corner, neighbour,
};

/// Чем кончился вызов `GroupSearch::advance`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GroupStep {
    /// Поиск окончен: раскрыты клетки всех юнитов или всё, куда от цели
    /// можно дойти. Пути отдаёт `path_from`.
    Finished,
    /// Предел работы исчерпан, поиск не окончен. Следующий вызов
    /// `advance` продолжит с того же места.
    NotFinished,
}

/// Поиск от клетки цели к клеткам юнитов группы. См. начало файла.
pub struct GroupSearch {
    target: CellCoord,
    // Четыре списка, по записи на клетку, под номером клетки.
    /// Стоимость лучшего найденного пути от цели до клетки.
    cost: Vec<u32>,
    /// Номер клетки, из которой в эту пришли лучшим путём. Юнит идёт
    /// по этим записям к цели.
    came_from: Vec<Option<u32>>,
    /// Клетка раскрыта: путь до неё окончательный.
    done: Vec<bool>,
    /// В клетке стоит юнит группы, и она ещё не раскрыта.
    wanted: Vec<bool>,
    /// Сколько таких клеток осталось. Ноль: поиск окончен.
    wanted_left: u32,
    /// Прямоугольник, в который вписаны клетки юнитов: левый нижний
    /// и правый верхний углы, оба входят.
    box_min: CellCoord,
    box_max: CellCoord,
    /// Клетки, до которых поиск дошёл, но которые ещё не раскрыл.
    queue: BinaryHeap<Reverse<QueueEntry>>,
    /// Сколько клеток раскрыто за все вызовы `advance`.
    expanded: u32,
    /// `advance` уже вернул `Finished`.
    finished: bool,
}

impl GroupSearch {
    /// Новый поиск от клетки `target` к клеткам `unit_cells`. Ни одна
    /// клетка ещё не раскрыта.
    ///
    /// Две клетки списка могут совпадать: в одной клетке стоят два
    /// юнита. Пустой список не ошибка: первый же `advance` вернёт
    /// `Finished`. Клетка вне карты это паника.
    pub fn new(map: &Map, target: CellCoord, unit_cells: &[CellCoord]) -> GroupSearch {
        if !map.contains(target) {
            panic_outside(map, "target", target);
        }

        let cell_count = map.size_x() as usize * map.size_y() as usize;
        let mut search = GroupSearch {
            target,
            cost: vec![NOT_REACHED; cell_count],
            came_from: vec![None; cell_count],
            done: vec![false; cell_count],
            wanted: vec![false; cell_count],
            wanted_left: 0,
            // Пока юнитов нет, прямоугольник это сама цель. С первым
            // юнитом он заменяется его клеткой.
            box_min: target,
            box_max: target,
            queue: BinaryHeap::new(),
            expanded: 0,
            finished: false,
        };

        for (index, unit_cell) in unit_cells.iter().enumerate() {
            if !map.contains(*unit_cell) {
                panic_outside(map, "unit", *unit_cell);
            }
            let number = cell_number(map, *unit_cell) as usize;
            // Два юнита в одной клетке считаются один раз.
            if !search.wanted[number] {
                search.wanted[number] = true;
                search.wanted_left += 1;
            }
            if index == 0 {
                search.box_min = *unit_cell;
                search.box_max = *unit_cell;
            } else {
                search.box_min.x = search.box_min.x.min(unit_cell.x);
                search.box_min.y = search.box_min.y.min(unit_cell.y);
                search.box_max.x = search.box_max.x.max(unit_cell.x);
                search.box_max.y = search.box_max.y.max(unit_cell.y);
            }
        }

        // Непроходимая цель: очередь остаётся пустой, и первый же
        // `advance` вернёт `Finished`, не раскрыв ни одной клетки.
        if map.is_passable(target) {
            let target_number = cell_number(map, target);
            search.cost[target_number as usize] = 0;
            let remaining = search.remaining_cost(target);
            search.queue.push(Reverse(QueueEntry {
                estimate: remaining,
                remaining,
                cell_number: target_number,
            }));
        }
        search
    }

    /// Клетка, от которой идёт поиск: клетка точки приказа.
    pub fn target(&self) -> CellCoord {
        self.target
    }

    /// Сколько клеток раскрыто за все вызовы `advance`.
    pub fn expanded(&self) -> u32 {
        self.expanded
    }

    /// Продолжает поиск: раскрывает не больше `max_cells` клеток.
    ///
    /// `map` это та же карта, что была передана в `new`. После
    /// `Finished` поиск окончен, ещё один вызов это паника.
    pub fn advance(&mut self, map: &Map, max_cells: u32) -> GroupStep {
        if self.finished {
            panic!("GroupSearch::advance: the search has already finished");
        }
        let cell_count = map.size_x() as usize * map.size_y() as usize;
        if cell_count != self.cost.len() {
            panic!(
                "GroupSearch::advance: the map has {cell_count} cells, \
                 the search was created for {}",
                self.cost.len()
            );
        }

        // Сколько клеток раскрыто в этом вызове.
        let mut expanded_now: u32 = 0;

        loop {
            // Клетки всех юнитов раскрыты: дальше искать незачем.
            // Проверка стоит раньше предела, чтобы поиск, которому
            // хватило работы ровно до предела, кончился в этом же
            // вызове, а не в следующем.
            if self.wanted_left == 0 {
                self.finished = true;
                return GroupStep::Finished;
            }
            // Предел проверяется до того, как клетка достана из очереди:
            // вызов с пределом 0 не раскрывает ничего.
            if expanded_now == max_cells {
                return GroupStep::NotFinished;
            }
            let entry = match self.queue.pop() {
                Some(Reverse(entry)) => entry,
                None => {
                    // Обойдено всё, куда от цели можно дойти. Юниты,
                    // чьи клетки остались нераскрытыми, отрезаны
                    // от цели или стоят в стене.
                    self.finished = true;
                    return GroupStep::Finished;
                }
            };
            let number = entry.cell_number as usize;
            if self.done[number] {
                // Устаревшая запись: к этой клетке потом нашёлся путь
                // короче, и она уже раскрыта по более ранней записи.
                // В предел такая запись не считается.
                continue;
            }
            self.done[number] = true;
            self.expanded += 1;
            expanded_now += 1;
            if self.wanted[number] {
                self.wanted[number] = false;
                self.wanted_left -= 1;
            }

            // От последней нужной клетки шагаем к соседям тоже: так
            // поиск доходит до клеток вокруг юнитов, и сдвинутый
            // на клетку юнит получит путь (см. `path_from`).
            let cell = cell_from_number(map, entry.cell_number);
            for (dx, dy) in DIRECTIONS {
                let Some(next) = neighbour(map, cell, dx, dy) else {
                    // За краем карты.
                    continue;
                };
                // Юнит пойдёт из `next` в `cell`, поиск шагает
                // навстречу. В непроходимую клетку поиск не заходит:
                // поэтому юнит в стене пути не получает.
                if !map.is_passable(next) {
                    continue;
                }
                let diagonal = dx != 0 && dy != 0;
                if diagonal && cuts_a_corner(map, cell, next) {
                    continue;
                }

                let step_cost = if diagonal {
                    DIAGONAL_COST
                } else {
                    STRAIGHT_COST
                };
                let new_cost = self.cost[number] + step_cost;
                let next_number = cell_number(map, next);
                // Строго меньше: при равной стоимости остаётся путь,
                // найденный первым.
                if new_cost < self.cost[next_number as usize] {
                    self.cost[next_number as usize] = new_cost;
                    self.came_from[next_number as usize] = Some(entry.cell_number);
                    let remaining = self.remaining_cost(next);
                    self.queue.push(Reverse(QueueEntry {
                        estimate: new_cost + remaining,
                        remaining,
                        cell_number: next_number,
                    }));
                }
            }
        }
    }

    /// Путь от клетки `from` до клетки цели: первая клетка `from`,
    /// последняя цель. `None`: поиск до клетки `from` не дошёл.
    ///
    /// Для клеток, переданных в `new`, путь кратчайший. Для любой
    /// другой клетки, до которой поиск успел дойти, путь разрешённый,
    /// но кратчайшим быть не обязан: поиск остановился раньше, чем
    /// закончил с ней. Так получает путь юнит, которого сдвинули, пока
    /// группа ждала.
    ///
    /// Вызов до `Finished` и клетка вне карты это паника.
    pub fn path_from(&self, map: &Map, from: CellCoord) -> Option<Vec<CellCoord>> {
        if !self.finished {
            panic!("GroupSearch::path_from: the search has not finished yet");
        }
        if !map.contains(from) {
            panic_outside(map, "from", from);
        }

        let mut number = cell_number(map, from);
        if self.cost[number as usize] == NOT_REACHED {
            return None;
        }
        // Идём по записям «откуда пришли», пока они не кончатся:
        // у клетки цели записи нет. Список сразу в нужном порядке,
        // переворачивать его, как в `PathSearch`, не надо.
        let mut path = vec![from];
        while let Some(previous) = self.came_from[number as usize] {
            path.push(cell_from_number(map, previous));
            number = previous;
        }
        Some(path)
    }

    /// Оценка остатка пути от клетки до группы: расстояние до ближней
    /// точки прямоугольника, если бы препятствий не было. Внутри
    /// прямоугольника ноль. Считается, как `remaining_cost`
    /// в `pathfinding.rs`: по диагонали, пока можно, остальное по прямой.
    fn remaining_cost(&self, from: CellCoord) -> u32 {
        let dx = distance_to_range(from.x, self.box_min.x, self.box_max.x);
        let dy = distance_to_range(from.y, self.box_min.y, self.box_max.y);
        let diagonal_steps = dx.min(dy);
        let straight_steps = dx.max(dy) - diagonal_steps;
        diagonal_steps * DIAGONAL_COST + straight_steps * STRAIGHT_COST
    }
}

/// На сколько число `value` выходит за отрезок от `low` до `high`.
/// Внутри отрезка ноль.
fn distance_to_range(value: u32, low: u32, high: u32) -> u32 {
    // `saturating_sub` вычитает, но ниже нуля не уходит: вместо
    // отрицательного ответа даёт ноль. Число не может быть сразу
    // и ниже отрезка, и выше, так что из двух разностей хотя бы одна
    // равна нулю, и ответ это большая из них.
    let below = low.saturating_sub(value);
    let above = value.saturating_sub(high);
    below.max(above)
}

/// Паника «клетка вне карты». `role` это `target`, `unit` или `from`.
/// Возвращаемый тип `!` значит, что функция не возвращается никогда.
fn panic_outside(map: &Map, role: &str, cell: CellCoord) -> ! {
    panic!(
        "GroupSearch: {role} cell ({}, {}) is outside the map of size {} x {}",
        cell.x,
        cell.y,
        map.size_x(),
        map.size_y()
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pathfinding::find_path;
    use crate::test_maps::{map_from, random_map};
    use proptest::prelude::*;

    fn cell(x: u32, y: u32) -> CellCoord {
        CellCoord { x, y }
    }

    /// Поиск, доведённый до конца за один вызов.
    fn finished_search(map: &Map, target: CellCoord, unit_cells: &[CellCoord]) -> GroupSearch {
        let mut search = GroupSearch::new(map, target, unit_cells);
        assert_eq!(search.advance(map, u32::MAX), GroupStep::Finished);
        search
    }

    /// Можно ли юниту шагнуть из клетки в клетку: они соседи, клетка
    /// назначения проходима, шаг по диагонали не срезает угол. Написано
    /// отдельно от поиска, чтобы проверять его, а не повторять. Такая же
    /// функция есть в тестах `pathfinding.rs`: это второе повторение.
    fn step_is_allowed(map: &Map, from: CellCoord, to: CellCoord) -> bool {
        let dx = from.x.abs_diff(to.x);
        let dy = from.y.abs_diff(to.y);
        if dx > 1 || dy > 1 || (dx == 0 && dy == 0) {
            return false;
        }
        if !map.is_passable(to) {
            return false;
        }
        if dx == 1 && dy == 1 {
            return map.is_passable(cell(to.x, from.y)) && map.is_passable(cell(from.x, to.y));
        }
        true
    }

    /// Стоимость пути: сумма стоимостей его шагов.
    fn path_cost(path: &[CellCoord]) -> u32 {
        let mut cost = 0;
        for pair in path.windows(2) {
            let diagonal = pair[0].x != pair[1].x && pair[0].y != pair[1].y;
            cost += if diagonal {
                DIAGONAL_COST
            } else {
                STRAIGHT_COST
            };
        }
        cost
    }

    /// Проверяет, что путь ведёт от `from` до `target` разрешёнными
    /// шагами.
    fn assert_path_is_valid(map: &Map, path: &[CellCoord], from: CellCoord, target: CellCoord) {
        assert_eq!(path.first(), Some(&from), "путь начинается не там");
        assert_eq!(path.last(), Some(&target), "путь кончается не там");
        for pair in path.windows(2) {
            assert!(
                step_is_allowed(map, pair[0], pair[1]),
                "шаг {:?} -> {:?} запрещён",
                pair[0],
                pair[1]
            );
        }
    }

    /// Путь юнита, который обязан существовать, уже проверенный.
    fn path_of(
        search: &GroupSearch,
        map: &Map,
        from: CellCoord,
        target: CellCoord,
    ) -> Vec<CellCoord> {
        let path = search.path_from(map, from).expect("путь должен быть");
        assert_path_is_valid(map, &path, from, target);
        path
    }

    /// Стоимость пути, который нашёл бы личный поиск юнита.
    fn own_cost(map: &Map, from: CellCoord, target: CellCoord) -> Option<u32> {
        find_path(map, from, target).map(|path| path_cost(&path))
    }

    /// Карта со стеной и проходом: поиску есть что обходить.
    fn map_with_a_gap() -> Map {
        map_from(&[
            "........", "........", "..####..", ".....#..", ".....#..", "........",
        ])
    }

    #[test]
    fn one_unit_on_an_open_map_gets_the_shortest_path() {
        let map = map_from(&[".....", ".....", "....."]);
        let (unit, target) = (cell(0, 0), cell(4, 2));
        let search = finished_search(&map, target, &[unit]);
        let path = path_of(&search, &map, unit, target);
        // Два шага по диагонали и два по прямой.
        assert_eq!(path_cost(&path), 48);
        assert_eq!(Some(path_cost(&path)), own_cost(&map, unit, target));
        assert_eq!(search.target(), target);
    }

    #[test]
    fn every_unit_of_a_group_gets_a_path_as_short_as_its_own() {
        let map = Map::new(8, 8);
        let target = cell(7, 6);
        let units = [cell(0, 0), cell(1, 0), cell(0, 1), cell(3, 2), cell(7, 0)];
        let search = finished_search(&map, target, &units);
        for unit in units {
            let path = path_of(&search, &map, unit, target);
            assert_eq!(
                Some(path_cost(&path)),
                own_cost(&map, unit, target),
                "{unit:?}"
            );
        }
    }

    #[test]
    fn paths_go_through_the_gap_in_a_wall() {
        let map = map_with_a_gap();
        let target = cell(3, 5);
        let units = [cell(2, 0), cell(3, 0), cell(4, 0), cell(4, 1)];
        let search = finished_search(&map, target, &units);
        for unit in units {
            // Запрет срезать угол проверяет `assert_path_is_valid`.
            let path = path_of(&search, &map, unit, target);
            assert_eq!(
                Some(path_cost(&path)),
                own_cost(&map, unit, target),
                "{unit:?}"
            );
            // По прямой через стену было бы 5 шагов; в обход больше.
            assert!(path.len() > 6, "{unit:?}");
        }
    }

    #[test]
    fn unit_in_a_closed_room_gets_no_path_and_the_rest_do() {
        let map = map_from(&[".......", ".###...", ".#.#...", ".###...", "......."]);
        let target = cell(6, 4);
        let (inside, outside) = (cell(2, 2), cell(0, 0));
        let search = finished_search(&map, target, &[inside, outside]);
        assert_eq!(search.path_from(&map, inside), None);
        path_of(&search, &map, outside, target);
        // Обойдено всё снаружи комнаты: 35 клеток без восьми стен
        // и без клетки внутри.
        assert_eq!(search.expanded(), 26);
    }

    #[test]
    fn target_in_a_wall_finishes_at_once_with_no_paths() {
        let map = map_from(&[".#."]);
        let target = cell(1, 0);
        let mut search = GroupSearch::new(&map, target, &[cell(0, 0), cell(2, 0)]);
        assert_eq!(search.advance(&map, u32::MAX), GroupStep::Finished);
        assert_eq!(search.expanded(), 0);
        assert_eq!(search.path_from(&map, cell(0, 0)), None);
        assert_eq!(search.path_from(&map, cell(2, 0)), None);
        assert_eq!(search.path_from(&map, target), None);
    }

    #[test]
    fn unit_in_a_wall_gets_no_path() {
        let map = map_from(&["..#.."]);
        let target = cell(0, 0);
        let (in_wall, beside) = (cell(2, 0), cell(1, 0));
        let search = finished_search(&map, target, &[in_wall, beside]);
        assert_eq!(search.path_from(&map, in_wall), None);
        path_of(&search, &map, beside, target);
    }

    #[test]
    fn two_units_in_one_cell_are_one_cell_to_reach() {
        let map = Map::new(6, 1);
        let target = cell(5, 0);
        let search = finished_search(&map, target, &[cell(2, 0), cell(2, 0)]);
        let path = path_of(&search, &map, cell(2, 0), target);
        assert_eq!(path.len(), 4);
    }

    #[test]
    fn unit_in_the_target_cell_has_a_path_of_one_cell() {
        let map = Map::new(4, 4);
        let target = cell(2, 2);
        let search = finished_search(&map, target, &[target]);
        assert_eq!(search.path_from(&map, target), Some(vec![target]));
        assert_eq!(search.expanded(), 1);
    }

    #[test]
    fn empty_group_finishes_at_once() {
        let map = Map::new(4, 4);
        let mut search = GroupSearch::new(&map, cell(2, 2), &[]);
        assert_eq!(search.advance(&map, u32::MAX), GroupStep::Finished);
        assert_eq!(search.expanded(), 0);
    }

    #[test]
    fn search_in_chunks_gives_the_same_paths_and_the_same_work() {
        let map = map_with_a_gap();
        let target = cell(3, 5);
        let units = [cell(2, 0), cell(4, 1), cell(7, 0)];
        let whole = finished_search(&map, target, &units);

        for chunk in [1, 3, 7] {
            let mut search = GroupSearch::new(&map, target, &units);
            let mut calls = 0;
            loop {
                let before = search.expanded();
                let step = search.advance(&map, chunk);
                calls += 1;
                assert!(
                    search.expanded() - before <= chunk,
                    "за вызов раскрыто больше предела"
                );
                if step == GroupStep::Finished {
                    break;
                }
            }
            assert!(calls > 1, "кусок {chunk}");
            assert_eq!(search.expanded(), whole.expanded(), "кусок {chunk}");
            for unit in units {
                assert_eq!(
                    search.path_from(&map, unit),
                    whole.path_from(&map, unit),
                    "кусок {chunk}, {unit:?}"
                );
            }
        }
    }

    #[test]
    fn limit_of_zero_changes_nothing() {
        let map = map_with_a_gap();
        let mut search = GroupSearch::new(&map, cell(3, 5), &[cell(2, 0)]);
        assert_eq!(search.advance(&map, 0), GroupStep::NotFinished);
        assert_eq!(search.expanded(), 0);
        // Поиск после этого идёт как обычно.
        assert_eq!(search.advance(&map, u32::MAX), GroupStep::Finished);
        path_of(&search, &map, cell(2, 0), cell(3, 5));
    }

    #[test]
    fn search_stops_when_every_unit_cell_is_reached() {
        // Юнит в двух клетках от цели на карте в 4096 клеток.
        let map = Map::new(64, 64);
        let search = finished_search(&map, cell(32, 32), &[cell(34, 32)]);
        assert!(search.expanded() < 20, "раскрыто {}", search.expanded());
    }

    #[test]
    fn estimate_pulls_the_search_towards_the_group() {
        // Группа в углу карты, цель в противоположном. Без оценки поиск
        // залил бы всю карту: юниты от цели дальше всех.
        let map = Map::new(64, 64);
        let mut units = Vec::new();
        for y in 2..6 {
            for x in 2..6 {
                units.push(cell(x, y));
            }
        }
        let search = finished_search(&map, cell(60, 60), &units);
        assert!(search.expanded() < 2048, "раскрыто {}", search.expanded());
    }

    #[test]
    fn cell_that_was_not_listed_gets_an_allowed_path_if_the_search_reached_it() {
        let map = Map::new(64, 64);
        let target = cell(40, 32);
        let search = finished_search(&map, target, &[cell(30, 32)]);
        // Сосед юнита: поиск дошёл до него, когда раскрывал клетку юнита.
        path_of(&search, &map, cell(29, 32), target);
        // Дальний угол карты: туда поиск не ходил.
        assert_eq!(search.path_from(&map, cell(0, 0)), None);
    }

    #[test]
    #[should_panic(expected = "target cell (9, 0) is outside the map")]
    fn target_outside_the_map_is_a_panic() {
        let map = Map::new(4, 4);
        GroupSearch::new(&map, cell(9, 0), &[cell(0, 0)]);
    }

    #[test]
    #[should_panic(expected = "unit cell (0, 9) is outside the map")]
    fn unit_cell_outside_the_map_is_a_panic() {
        let map = Map::new(4, 4);
        GroupSearch::new(&map, cell(0, 0), &[cell(1, 1), cell(0, 9)]);
    }

    #[test]
    #[should_panic(expected = "the search has already finished")]
    fn advance_after_finished_is_a_panic() {
        let map = Map::new(4, 4);
        let mut search = finished_search(&map, cell(0, 0), &[cell(3, 3)]);
        search.advance(&map, 1);
    }

    #[test]
    #[should_panic(expected = "the search has not finished yet")]
    fn path_before_finished_is_a_panic() {
        let map = Map::new(4, 4);
        let mut search = GroupSearch::new(&map, cell(0, 0), &[cell(3, 3)]);
        assert_eq!(search.advance(&map, 1), GroupStep::NotFinished);
        search.path_from(&map, cell(3, 3));
    }

    #[test]
    #[should_panic(expected = "from cell (4, 4) is outside the map")]
    fn path_from_a_cell_outside_the_map_is_a_panic() {
        let map = Map::new(4, 4);
        let search = finished_search(&map, cell(0, 0), &[cell(3, 3)]);
        search.path_from(&map, cell(4, 4));
    }

    proptest! {
        /// На случайной карте со случайными препятствиями путь каждого
        /// юнита либо разрешённый и стоит столько же, сколько его
        /// личный поиск, либо его нет у обоих поисков.
        #[test]
        fn group_paths_cost_the_same_as_own_paths_on_random_maps(
            size_x in 1u32..=12,
            size_y in 1u32..=12,
            walls in prop::collection::vec(0u8..10, 144),
            target_x in 0u32..12,
            target_y in 0u32..12,
            // До пяти юнитов; пара чисел это клетка.
            unit_places in prop::collection::vec((0u32..12, 0u32..12), 0..=5),
        ) {
            let map = random_map(size_x, size_y, &walls);
            // Остаток от деления кладёт клетку внутрь карты любого размера.
            let target = cell(target_x % size_x, target_y % size_y);
            let mut units = Vec::new();
            for (x, y) in unit_places {
                units.push(cell(x % size_x, y % size_y));
            }

            let search = finished_search(&map, target, &units);
            let again = finished_search(&map, target, &units);
            for unit in units {
                let path = search.path_from(&map, unit);
                // Тот же запрос ещё раз даёт тот же путь.
                prop_assert_eq!(&path, &again.path_from(&map, unit));

                if !map.is_passable(unit) {
                    // Личный поиск умеет выйти из стены, групповой нет.
                    prop_assert_eq!(path, None);
                    continue;
                }
                match path {
                    Some(path) => {
                        assert_path_is_valid(&map, &path, unit, target);
                        prop_assert_eq!(Some(path_cost(&path)), own_cost(&map, unit, target));
                    }
                    None => prop_assert_eq!(own_cost(&map, unit, target), None),
                }
            }
        }
    }
}
