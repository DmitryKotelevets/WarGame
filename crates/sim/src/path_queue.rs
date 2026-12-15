//! Очередь запросов пути с пределом работы на тик.
//!
//! Приказ «иди в точку» не считает путь сам: он ставит сюда запрос
//! «юниту нужен путь до точки». Система `process_path_requests` каждый
//! тик обслуживает запросы по порядку прихода и раскрывает на всех
//! вместе не больше `PATH_CELLS_PER_TICK` клеток. Поиск, который
//! не уложился, остаётся начатым и продолжается в следующем тике с того
//! же места (`PathSearch`). Поэтому время тика не зависит от того,
//! сколько приказов пришло и насколько трудны пути.
//!
//! Правила:
//! - у юнита не больше одного запроса: новый приказ убирает прежний
//!   запрос и встаёт в конец очереди;
//! - пока запрос ждёт, юнит стоит: путь у него очищен приказом. Поиск
//!   идёт от места, где юнит и будет, когда путь придёт;
//! - начатый поиск бывает только у первого запроса в очереди;
//! - бюджет, оставшийся после готового пути, достаётся следующему
//!   запросу в том же тике. Пока бюджета хватает, путь готов в тике
//!   приказа, и юнит в том же тике делает первый шаг.
//!
//! В предел входит только поиск по клеткам. Сглаживание готового пути
//! делается сверх него: оно намного дешевле поиска.
//!
//! Хеш. В хеш входят запросы и, для начатого поиска, его старт, цель
//! и число раскрытых клеток. Рабочие списки поиска в хеш не пишутся:
//! они однозначно получаются из карты, старта, цели и числа раскрытых
//! клеток, а запись их целиком стоила бы трёх обходов карты на каждый
//! хеш.

use crate::hash::StateHasher;
use crate::map::{CellCoord, Map};
use crate::pathfinding::{PathSearch, SearchStep};
use crate::unit::UnitId;
use crate::unit_path::points_from_cells;
use crate::vec2::Vec2Fixed;
use crate::world::World;

/// Сколько клеток поиск пути раскрывает за один тик на все запросы
/// вместе. Число предварительное, не измеренное: подбирается замером
/// тика на многих юнитах. На карте 32 на 32 это любой поиск целиком.
pub const PATH_CELLS_PER_TICK: u32 = 2000;

/// Запрос пути: юниту `unit` нужен путь от места, где он стоит,
/// до точки `target`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PathRequest {
    pub unit: UnitId,
    pub target: Vec2Fixed,
}

/// Очередь запросов пути. Лежит в `World`.
pub struct PathQueue {
    /// Запросы по порядку прихода: первым обслуживается первый.
    requests: Vec<PathRequest>,
    /// Начатый и не оконченный поиск для первого запроса. `None`:
    /// очередь пуста или первый запрос ещё не начат.
    active: Option<PathSearch>,
}

impl PathQueue {
    /// Пустая очередь.
    pub fn new() -> PathQueue {
        PathQueue {
            requests: Vec::new(),
            active: None,
        }
    }

    /// Сколько запросов ждёт.
    pub fn len(&self) -> usize {
        self.requests.len()
    }

    /// Запросов нет.
    pub fn is_empty(&self) -> bool {
        self.requests.is_empty()
    }

    /// Запросы по порядку обслуживания.
    pub fn requests(&self) -> &[PathRequest] {
        &self.requests
    }

    /// Сколько клеток уже раскрыл начатый поиск. `None`: начатого
    /// поиска нет.
    pub fn active_search_expanded(&self) -> Option<u32> {
        // `as_ref` даёт `Option` со ссылкой на поиск, `map` применяет
        // функцию к тому, что внутри, а `None` оставляет как есть.
        self.active.as_ref().map(|search| search.expanded())
    }

    /// Ставит запрос в конец очереди. Прежний запрос того же юнита
    /// убирается; если по нему уже шёл поиск, поиск бросается.
    pub fn add(&mut self, request: PathRequest) {
        // `position` ищет номер первого элемента, для которого условие
        // верно. Больше одного запроса у юнита не бывает.
        let previous = self
            .requests
            .iter()
            .position(|waiting| waiting.unit == request.unit);
        match previous {
            Some(0) => self.remove_first(),
            Some(index) => {
                self.requests.remove(index);
            }
            None => {}
        }
        self.requests.push(request);
    }

    /// Убирает первый запрос вместе с его поиском: запрос обслужен
    /// или отменён.
    fn remove_first(&mut self) {
        self.requests.remove(0);
        self.active = None;
    }

    /// Записывает очередь в хеш мира.
    pub fn hash_into(&self, hasher: &mut StateHasher) {
        // Разбор на поля целиком: новое поле без строки в хеше
        // не скомпилируется.
        let PathQueue { requests, active } = self;

        let request_count = match u64::try_from(requests.len()) {
            Ok(count) => count,
            Err(_) => panic!("PathQueue: request count does not fit in u64"),
        };
        // Сначала число запросов: иначе конец очереди нельзя было бы
        // отличить от того, что записано в хеш после неё.
        hasher.write_u64(request_count);
        for request in requests {
            let PathRequest { unit, target } = *request;
            let UnitId { index, generation } = unit;
            let Vec2Fixed { x, y } = target;
            hasher.write_u32(index);
            hasher.write_u32(generation);
            hasher.write_i64(x.raw());
            hasher.write_i64(y.raw());
        }

        // Начатый поиск: старт, цель и сколько клеток раскрыто.
        // Остальное его состояние из этого однозначно следует
        // (см. начало файла).
        match active {
            Some(search) => {
                hasher.write_bool(true);
                let CellCoord { x, y } = search.start();
                hasher.write_u32(x);
                hasher.write_u32(y);
                let CellCoord { x, y } = search.goal();
                hasher.write_u32(x);
                hasher.write_u32(y);
                hasher.write_u32(search.expanded());
            }
            None => hasher.write_bool(false),
        }
    }

    /// Проверяет правила очереди. Нарушение это паника.
    pub fn check_invariants(&self, map: &Map) {
        // Каждая пара запросов сравнивается один раз. Запросов бывает
        // не больше, чем юнитов, а проверка идёт только в отладочной
        // сборке.
        for (index, request) in self.requests.iter().enumerate() {
            for later in &self.requests[index + 1..] {
                if later.unit == request.unit {
                    panic!("PathQueue: two requests for one unit {:?}", request.unit);
                }
            }
        }

        if let Some(search) = &self.active {
            if self.requests.is_empty() {
                panic!("PathQueue: a search is in progress but the queue is empty");
            }
            let cell_count = map.size_x() * map.size_y();
            if search.expanded() > cell_count {
                panic!(
                    "PathQueue: the search expanded {} cells, the map has only {cell_count}",
                    search.expanded()
                );
            }
        }
    }
}

impl Default for PathQueue {
    fn default() -> PathQueue {
        PathQueue::new()
    }
}

/// Система: обслуживает запросы пути в пределах бюджета тика.
/// В `World::step()` идёт после команд и перед движением.
pub fn process_path_requests(world: &mut World) {
    process_with_budget(world, PATH_CELLS_PER_TICK);
}

/// То же с заданным бюджетом: раскрывает не больше `budget` клеток
/// на все запросы вместе. Отдельная функция, чтобы тесты могли задать
/// маленький бюджет на маленькой карте.
pub fn process_with_budget(world: &mut World, budget: u32) {
    let mut budget_left = budget;

    loop {
        let request = match world.path_queue.requests.first() {
            Some(request) => *request,
            // Очередь пуста: работы нет.
            None => return,
        };

        let unit = match world.units.get_mut(request.unit) {
            Some(unit) => unit,
            None => {
                // Юнита уже нет: он погиб, пока запрос ждал. Это обычный
                // случай, запрос выбрасывается.
                world.path_queue.remove_first();
                continue;
            }
        };

        let search = match world.path_queue.active.as_mut() {
            // Поиск начат в прошлом тике: продолжаем.
            Some(search) => search,
            None => {
                let start = world.map.cell_at(unit.position);
                let goal = world.map.cell_at(request.target);
                match (start, goal) {
                    // `insert` кладёт значение в `Option` и возвращает
                    // ссылку на него.
                    (Some(start), Some(goal)) => world
                        .path_queue
                        .active
                        .insert(PathSearch::new(&world.map, start, goal)),
                    (None, _) | (_, None) => {
                        // Вне карты сетки нет: юнит идёт по прямой
                        // (временное правило, см. `unit_path.rs`).
                        // Искать нечего, бюджет не тратится.
                        unit.path = vec![request.target];
                        world.path_queue.remove_first();
                        continue;
                    }
                }
            }
        };

        let expanded_before = search.expanded();
        let step = search.advance(&world.map, budget_left);
        budget_left -= search.expanded() - expanded_before;

        match step {
            SearchStep::Found(cells) => {
                unit.path = points_from_cells(&world.map, &cells, request.target);
                world.path_queue.remove_first();
            }
            SearchStep::NoPath => {
                // Цель в стене или до неё не дойти. Юнит остаётся
                // стоять: путь у него очищен ещё приказом.
                world.path_queue.remove_first();
            }
            SearchStep::NotFinished => {
                // Бюджет тика кончился. Поиск остаётся начатым
                // и продолжится в следующем тике.
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{Command, apply_commands};
    use crate::invariants::check_invariants;
    use crate::test_maps::map_from;
    use crate::tick::Tick;
    use crate::unit_path::path_for_unit;

    /// Точка мира из двух целых.
    fn point(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::from_ints(x, y)
    }

    /// Мир с пустой картой 8 на 8 клеток; клетка это 2 метра.
    fn open_world() -> World {
        World::new(0, Map::new(8, 8))
    }

    /// Приказ юниту и его применение без шага мира: запрос встаёт
    /// в очередь, но не обслуживается. Дальше тест сам вызывает
    /// `process_with_budget` с нужным бюджетом.
    fn order(world: &mut World, unit: UnitId, target: Vec2Fixed) {
        world.schedule_command(world.tick, Command::MoveTo { unit, target });
        apply_commands(world);
    }

    /// Путь юнита.
    fn path_of(world: &World, unit: UnitId) -> Vec<Vec2Fixed> {
        // `clone` нужен по смыслу: тест сравнивает снимок пути.
        world
            .units
            .get(unit)
            .expect("юнит никто не удалял")
            .path
            .clone()
    }

    // В тестах ниже юнит идёт вдоль ряда клеток пустой карты:
    // из клетки (0, y) в клетку (5, y). Такой поиск раскрывает ровно
    // шесть клеток, сам ряд: у клеток ряда оценка 50, у любой клетки
    // в стороне от него не меньше 58.

    #[test]
    fn order_puts_a_request_and_the_unit_waits() {
        let mut world = open_world();
        let id = world.units.spawn(point(1, 1));
        order(&mut world, id, point(11, 1));

        assert_eq!(
            world.path_queue.requests(),
            &[PathRequest {
                unit: id,
                target: point(11, 1)
            }]
        );
        assert_eq!(path_of(&world, id), Vec::new());
    }

    #[test]
    fn with_enough_budget_the_path_is_ready_in_the_tick_of_the_order() {
        let map = map_from(&[".......", ".####..", "......."]);
        let expected = path_for_unit(&map, point(5, 1), point(5, 5)).expect("путь есть");
        // Путь идёт в обход стены: в нём больше одной точки.
        assert_eq!(expected.len(), 3);

        let mut world = World::new(0, map);
        let id = world.units.spawn(point(5, 1));
        order(&mut world, id, point(5, 5));
        process_with_budget(&mut world, PATH_CELLS_PER_TICK);

        assert_eq!(path_of(&world, id), expected);
        assert!(world.path_queue.is_empty());
        assert_eq!(world.path_queue.active_search_expanded(), None);
    }

    #[test]
    fn step_serves_the_request_before_movement() {
        let mut world = open_world();
        let id = world.units.spawn(point(1, 1));
        world.schedule_command(
            Tick::ZERO,
            Command::MoveTo {
                unit: id,
                target: point(11, 1),
            },
        );
        world.step();

        // Путь получен и первый шаг сделан в тике приказа.
        assert!(world.path_queue.is_empty());
        assert_eq!(path_of(&world, id), vec![point(11, 1)]);
        let unit = world.units.get(id).expect("юнит никто не удалял");
        assert_ne!(unit.position, point(1, 1));
    }

    #[test]
    fn with_a_small_budget_the_search_takes_several_ticks() {
        let mut world = open_world();
        let id = world.units.spawn(point(1, 1));
        order(&mut world, id, point(11, 1));

        // Шесть клеток по две за тик: путь готов на третьем.
        process_with_budget(&mut world, 2);
        assert_eq!(world.path_queue.active_search_expanded(), Some(2));
        assert_eq!(world.path_queue.len(), 1);
        assert_eq!(path_of(&world, id), Vec::new());

        process_with_budget(&mut world, 2);
        assert_eq!(world.path_queue.active_search_expanded(), Some(4));
        assert_eq!(path_of(&world, id), Vec::new());

        process_with_budget(&mut world, 2);
        assert_eq!(world.path_queue.active_search_expanded(), None);
        assert!(world.path_queue.is_empty());
        assert_eq!(path_of(&world, id), vec![point(11, 1)]);
    }

    #[test]
    fn requests_are_served_in_the_order_they_came() {
        let mut world = open_world();
        let first = world.units.spawn(point(1, 1));
        let second = world.units.spawn(point(1, 5));
        order(&mut world, first, point(11, 1));
        order(&mut world, second, point(11, 5));

        // Бюджет 8: шесть клеток первому, две второму.
        process_with_budget(&mut world, 8);
        assert_eq!(path_of(&world, first), vec![point(11, 1)]);
        assert_eq!(path_of(&world, second), Vec::new());
        assert_eq!(world.path_queue.len(), 1);
        assert_eq!(world.path_queue.requests()[0].unit, second);
        assert_eq!(world.path_queue.active_search_expanded(), Some(2));

        // Второму осталось четыре клетки.
        process_with_budget(&mut world, 8);
        assert_eq!(path_of(&world, second), vec![point(11, 5)]);
        assert!(world.path_queue.is_empty());
    }

    #[test]
    fn budget_left_by_one_request_goes_to_the_next() {
        let mut world = open_world();
        let first = world.units.spawn(point(1, 1));
        let second = world.units.spawn(point(1, 5));
        order(&mut world, first, point(11, 1));
        order(&mut world, second, point(11, 5));

        // Ровно на два поиска по шесть клеток.
        process_with_budget(&mut world, 12);
        assert_eq!(path_of(&world, first), vec![point(11, 1)]);
        assert_eq!(path_of(&world, second), vec![point(11, 5)]);
        assert!(world.path_queue.is_empty());
    }

    #[test]
    fn zero_budget_serves_nothing() {
        let mut world = open_world();
        let id = world.units.spawn(point(1, 1));
        order(&mut world, id, point(11, 1));
        process_with_budget(&mut world, 0);

        assert_eq!(world.path_queue.len(), 1);
        assert_eq!(world.path_queue.active_search_expanded(), Some(0));
        assert_eq!(path_of(&world, id), Vec::new());
    }

    #[test]
    fn new_order_replaces_the_request_and_drops_its_search() {
        let mut world = open_world();
        let id = world.units.spawn(point(1, 1));
        order(&mut world, id, point(11, 1));
        process_with_budget(&mut world, 2);
        assert_eq!(world.path_queue.active_search_expanded(), Some(2));

        order(&mut world, id, point(1, 11));

        assert_eq!(
            world.path_queue.requests(),
            &[PathRequest {
                unit: id,
                target: point(1, 11)
            }]
        );
        assert_eq!(world.path_queue.active_search_expanded(), None);

        // Обслуживается новый запрос, а не старый.
        process_with_budget(&mut world, PATH_CELLS_PER_TICK);
        assert_eq!(path_of(&world, id), vec![point(1, 11)]);
    }

    #[test]
    fn new_order_moves_the_request_to_the_end_of_the_queue() {
        let mut world = open_world();
        let first = world.units.spawn(point(1, 1));
        let second = world.units.spawn(point(1, 5));
        let third = world.units.spawn(point(1, 9));
        order(&mut world, first, point(11, 1));
        order(&mut world, second, point(11, 5));
        order(&mut world, third, point(11, 9));
        // Поиск первого начат.
        process_with_budget(&mut world, 2);

        // Новый приказ второму: чужой начатый поиск не тронут.
        order(&mut world, second, point(11, 7));

        let units: Vec<UnitId> = world
            .path_queue
            .requests()
            .iter()
            .map(|request| request.unit)
            .collect();
        assert_eq!(units, vec![first, third, second]);
        assert_eq!(world.path_queue.active_search_expanded(), Some(2));
    }

    #[test]
    fn new_order_stops_a_moving_unit_until_the_path_comes() {
        let mut world = open_world();
        let id = world.units.spawn(point(1, 1));
        order(&mut world, id, point(11, 1));
        process_with_budget(&mut world, PATH_CELLS_PER_TICK);
        assert_eq!(path_of(&world, id), vec![point(11, 1)]);

        order(&mut world, id, point(1, 11));
        assert_eq!(path_of(&world, id), Vec::new());
    }

    #[test]
    fn request_of_a_removed_unit_is_dropped() {
        let mut world = open_world();
        let dies = world.units.spawn(point(1, 1));
        let stays = world.units.spawn(point(1, 5));
        order(&mut world, dies, point(11, 1));
        order(&mut world, stays, point(11, 5));
        // Поиск для первого начат, потом юнит гибнет.
        process_with_budget(&mut world, 2);
        world.units.mark_for_removal(dies);
        world.units.remove_marked();

        process_with_budget(&mut world, PATH_CELLS_PER_TICK);

        assert!(world.path_queue.is_empty());
        assert_eq!(world.path_queue.active_search_expanded(), None);
        assert_eq!(path_of(&world, stays), vec![point(11, 5)]);
    }

    #[test]
    fn target_in_a_wall_leaves_the_unit_standing() {
        let mut world = World::new(0, map_from(&[".......", ".####..", "......."]));
        let id = world.units.spawn(point(5, 1));
        // Точка (5, 3) лежит в клетке стены (2, 1).
        order(&mut world, id, point(5, 3));
        process_with_budget(&mut world, PATH_CELLS_PER_TICK);

        assert!(world.path_queue.is_empty());
        assert_eq!(path_of(&world, id), Vec::new());
    }

    #[test]
    fn unreachable_target_leaves_the_unit_standing() {
        let room = map_from(&[".....", ".###.", ".#.#.", ".###.", "....."]);
        let mut world = World::new(0, room);
        let id = world.units.spawn(point(1, 1));
        // Точка (5, 5) это середина комнаты без входа.
        order(&mut world, id, point(5, 5));
        process_with_budget(&mut world, PATH_CELLS_PER_TICK);

        assert!(world.path_queue.is_empty());
        assert_eq!(path_of(&world, id), Vec::new());
    }

    #[test]
    fn outside_the_map_the_path_is_ready_at_once_and_costs_nothing() {
        let mut world = open_world();
        let outside = world.units.spawn(point(-3, 1));
        let inside = world.units.spawn(point(1, 1));
        order(&mut world, outside, point(5, 5));
        order(&mut world, inside, point(5, 100));
        // Бюджета нет совсем, но поиск и не нужен.
        process_with_budget(&mut world, 0);

        assert!(world.path_queue.is_empty());
        assert_eq!(path_of(&world, outside), vec![point(5, 5)]);
        assert_eq!(path_of(&world, inside), vec![point(5, 100)]);
    }

    #[test]
    fn long_search_is_spread_over_ticks_with_the_real_budget() {
        // Карта 64 на 64, цель в комнате без входа. Клеток 4096, восемь
        // в стенах комнаты, одна внутри: дойти можно до 4087. Бюджет
        // 2000: первый тик 2000 клеток, второй 4000, на третьем поиск
        // кончается.
        let mut map = Map::new(64, 64);
        for x in 59..=61 {
            for y in 59..=61 {
                if x != 60 || y != 60 {
                    map.set_passable(CellCoord { x, y }, false);
                }
            }
        }
        let mut world = World::new(0, map);
        let id = world.units.spawn(point(1, 1));
        // Точка (121, 121) лежит в клетке (60, 60).
        world.schedule_command(
            Tick::ZERO,
            Command::MoveTo {
                unit: id,
                target: point(121, 121),
            },
        );

        world.step();
        assert_eq!(world.path_queue.active_search_expanded(), Some(2000));
        world.step();
        assert_eq!(world.path_queue.active_search_expanded(), Some(4000));
        world.step();
        assert_eq!(world.path_queue.active_search_expanded(), None);
        assert!(world.path_queue.is_empty());

        let unit = world.units.get(id).expect("юнит никто не удалял");
        assert_eq!(unit.position, point(1, 1));
        assert_eq!(unit.path, Vec::new());
    }

    /// Мир с одним юнитом и одним запросом, поиск начат и раскрыл
    /// `expanded` клеток.
    fn world_with_a_search(target: Vec2Fixed, expanded: u32) -> World {
        let mut world = open_world();
        let id = world.units.spawn(point(1, 1));
        order(&mut world, id, target);
        process_with_budget(&mut world, expanded);
        world
    }

    #[test]
    fn hash_depends_on_the_request() {
        let mut without = open_world();
        without.units.spawn(point(1, 1));

        let mut with = open_world();
        let id = with.units.spawn(point(1, 1));
        with.path_queue.add(PathRequest {
            unit: id,
            target: point(11, 1),
        });

        assert_ne!(without.hash(), with.hash());
    }

    #[test]
    fn hash_depends_on_the_target_of_the_request() {
        // Обе цели лежат в одной клетке (5, 0): миры отличаются только
        // точкой в запросе.
        let first = world_with_a_search(point(11, 1), 2);
        let second = world_with_a_search(Vec2Fixed::from_ints(10, 1), 2);
        assert_ne!(first.hash(), second.hash());
    }

    #[test]
    fn hash_depends_on_the_work_done_by_the_search() {
        let first = world_with_a_search(point(11, 1), 2);
        let second = world_with_a_search(point(11, 1), 3);
        assert_ne!(first.hash(), second.hash());
    }

    #[test]
    fn hash_tells_a_started_search_from_a_waiting_request() {
        // Поиск начат, но не раскрыл ни одной клетки.
        let started = world_with_a_search(point(11, 1), 0);

        let mut waiting = open_world();
        let id = waiting.units.spawn(point(1, 1));
        order(&mut waiting, id, point(11, 1));

        assert_ne!(started.hash(), waiting.hash());
    }

    #[test]
    fn world_with_a_search_in_progress_passes_the_invariants() {
        let world = world_with_a_search(point(11, 1), 2);
        check_invariants(&world);
    }

    #[test]
    #[should_panic(expected = "two requests for one unit")]
    fn two_requests_for_one_unit_break_the_invariants() {
        let mut world = open_world();
        let id = world.units.spawn(point(1, 1));
        let request = PathRequest {
            unit: id,
            target: point(11, 1),
        };
        // В обход `add`: он бы убрал первый запрос.
        world.path_queue.requests.push(request);
        world.path_queue.requests.push(request);
        check_invariants(&world);
    }

    #[test]
    #[should_panic(expected = "waits for a path but already has one")]
    fn unit_with_a_request_and_a_path_breaks_the_invariants() {
        let mut world = open_world();
        let id = world.units.spawn(point(1, 1));
        order(&mut world, id, point(11, 1));
        let unit = world.units.get_mut(id).expect("юнит только что создан");
        unit.path = vec![point(3, 3)];
        check_invariants(&world);
    }
}
