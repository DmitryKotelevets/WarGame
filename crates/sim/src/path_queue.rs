//! Очередь запросов пути с пределом работы на тик.
//!
//! Приказ не считает путь сам: он ставит сюда запрос. Запросы бывают
//! двух видов (`Waiting`): личный, «юниту нужен путь до точки», и
//! групповой, «группе нужны пути до мест в строю». Личный ищет путь
//! поиском `PathSearch`; групповой одним поиском на всех, как именно,
//! описано в `group_request.rs`.
//!
//! Система `process_path_requests` каждый тик обслуживает запросы
//! по порядку прихода и раскрывает на всех вместе не больше
//! `PATH_CELLS_PER_TICK` клеток. Поиск, который не уложился, остаётся
//! начатым и продолжается в следующем тике с того же места. Поэтому
//! время тика не зависит от того, сколько приказов пришло и насколько
//! трудны пути.
//!
//! Правила:
//! - юнит ждёт путь не больше чем в одном запросе, личном или групповом:
//!   новый приказ убирает его из прежнего. Новый запрос встаёт в конец
//!   очереди;
//! - порядок один на оба вида. Если бы группы шли первыми, частые
//!   групповые приказы могли бы не пускать одиночные сколько угодно
//!   долго;
//! - пока запрос ждёт, юнит стоит: путь у него очищен приказом;
//! - личный запрос ставит не только приказ, но и юнит, потерявший точку
//!   пути (`lost_point.rs`). Для очереди это такой же запрос;
//! - начатая работа бывает только у первого запроса в очереди;
//! - бюджет, оставшийся после готового пути, достаётся следующему
//!   запросу в том же тике. Пока бюджета хватает, путь готов в тике
//!   приказа, и юнит в том же тике делает первый шаг.
//!
//! В предел клеток входит только поиск. Сглаживание одного готового пути
//! делается сверх него: оно намного дешевле поиска. Групповой поиск
//! отдаёт сотни путей сразу, поэтому у их раздачи свой предел,
//! `GROUP_PATHS_PER_TICK`.
//!
//! Хеш. В хеш входят запросы и, для начатого поиска, его старт, цель
//! и число раскрытых клеток. Рабочие списки поиска в хеш не пишутся:
//! они однозначно получаются из карты, старта, цели и числа раскрытых
//! клеток, а запись их целиком стоила бы трёх обходов карты на каждый
//! хеш.

use crate::group_request::{GroupRequest, GroupWork};
use crate::hash::StateHasher;
use crate::map::{CellCoord, Map};
use crate::pathfinding::{PathSearch, SearchStep};
use crate::unit::{UnitId, UnitState};
use crate::unit_path::{connect_ends, points_from_cells};
use crate::vec2::Vec2Fixed;
use crate::world::World;
use crate::wreck::{clear_path, move_aside};

/// Сколько клеток поиск пути раскрывает за один тик на все запросы
/// вместе. Число предварительное, не измеренное: подбирается замером
/// тика на многих юнитах. На карте 32 на 32 это любой поиск целиком.
pub const PATH_CELLS_PER_TICK: u32 = 2000;

/// Сколько юнитов за один тик получают путь от групповых поисков,
/// на все группы вместе. Ограничивает сглаживание путей.
///
/// Измерено в шаге 6.12.2, карта 256 на 256 клеток, 300 юнитов: при 20
/// самый долгий тик 1,6 мс, при 50 уже 3,9 мс при цели 2 мс. До этого
/// шага предел был 50: сглаживание не учитывало ширину корпуса и стоило
/// дешевле. Цена: последний из 300 юнитов трогается на 9 тиков позже.
pub const GROUP_PATHS_PER_TICK: u32 = 20;

/// Запрос пути: юниту `unit` нужен путь от места, где он стоит,
/// до точки `target`.
///
/// `Copy` у запроса нет: внутри лежит список.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PathRequest {
    pub unit: UnitId,
    pub target: Vec2Fixed,
    /// Точки, которые юнит пройдёт после `target`. У приказа список пуст:
    /// `target` и есть конец пути. Не пуст он у обхода (`lost_point.rs`):
    /// ищется дорога только до потерянной точки, а остаток прежнего пути
    /// ждёт здесь.
    pub after: Vec<Vec2Fixed>,
}

/// Элемент очереди: личный или групповой запрос.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Waiting {
    Unit(PathRequest),
    Group(GroupRequest),
}

/// Начатая работа по первому запросу. Вид тот же, что у запроса:
/// это проверяет `check_invariants`.
enum ActiveSearch {
    Unit(PathSearch),
    Group(GroupWork),
}

/// Чем кончилось обслуживание первого запроса.
enum Served {
    /// Запрос обслужен и убран: можно браться за следующий.
    Done,
    /// Предел тика исчерпан, запрос остаётся первым.
    LimitReached,
}

/// Очередь запросов пути. Лежит в `World`.
pub struct PathQueue {
    /// Запросы по порядку прихода: первым обслуживается первый.
    requests: Vec<Waiting>,
    /// Начатая и не оконченная работа по первому запросу. `None`:
    /// очередь пуста или первый запрос ещё не начат.
    active: Option<ActiveSearch>,
}

impl PathQueue {
    /// Пустая очередь.
    pub fn new() -> PathQueue {
        PathQueue {
            requests: Vec::new(),
            active: None,
        }
    }

    /// Сколько запросов ждёт. Группа это один запрос.
    pub fn len(&self) -> usize {
        self.requests.len()
    }

    /// Запросов нет.
    pub fn is_empty(&self) -> bool {
        self.requests.is_empty()
    }

    /// Запросы по порядку обслуживания.
    pub fn requests(&self) -> &[Waiting] {
        &self.requests
    }

    /// Сколько клеток уже раскрыл начатый поиск. `None`: начатого
    /// поиска нет.
    pub fn active_search_expanded(&self) -> Option<u32> {
        match &self.active {
            Some(ActiveSearch::Unit(search)) => Some(search.expanded()),
            Some(ActiveSearch::Group(work)) => Some(work.expanded()),
            None => None,
        }
    }

    /// Поиск первой группы окончен, и её юнитам раздаются пути.
    pub fn is_handing_out(&self) -> bool {
        match &self.active {
            Some(ActiveSearch::Group(work)) => work.is_handing_out(),
            Some(ActiveSearch::Unit(_)) | None => false,
        }
    }

    /// Юниты, которые ждут путь, во всех запросах по порядку.
    pub fn waiting_units(&self) -> Vec<UnitId> {
        let mut units = Vec::new();
        for waiting in &self.requests {
            match waiting {
                Waiting::Unit(request) => units.push(request.unit),
                Waiting::Group(group) => {
                    for member in &group.members {
                        units.push(member.unit);
                    }
                }
            }
        }
        units
    }

    /// Ставит личный запрос в конец очереди. Прежний запрос того же
    /// юнита убирается; если по нему уже шёл поиск, поиск бросается.
    pub fn add(&mut self, request: PathRequest) {
        self.forget_unit(request.unit);
        self.requests.push(Waiting::Unit(request));
    }

    /// Ставит групповой запрос в конец очереди. Каждый его юнит убирается
    /// из прежнего запроса. Группа без юнитов не ставится: ждать некому.
    pub fn add_group(&mut self, group: GroupRequest) {
        for member in &group.members {
            self.forget_unit(member.unit);
        }
        if !group.members.is_empty() {
            self.requests.push(Waiting::Group(group));
        }
    }

    /// Убирает юнит из запроса, в котором он ждёт. Запрос, где больше
    /// никого не осталось, уходит из очереди.
    pub fn forget_unit(&mut self, unit: UnitId) {
        for index in 0..self.requests.len() {
            let nobody_waits = match &mut self.requests[index] {
                Waiting::Unit(request) => request.unit == unit,
                Waiting::Group(group) => {
                    // `retain` оставляет в списке тех, для кого условие
                    // верно. Начатый поиск группы продолжается: остальным
                    // он нужен.
                    group.members.retain(|member| member.unit != unit);
                    group.members.is_empty()
                }
            };
            if nobody_waits {
                self.remove(index);
                // Больше одного запроса у юнита не бывает.
                return;
            }
        }
    }

    /// Убирает запрос с номером `index`: он обслужен или отменён.
    /// Вместе с первым запросом уходит и начатая по нему работа.
    fn remove(&mut self, index: usize) {
        self.requests.remove(index);
        if index == 0 {
            self.active = None;
        }
    }

    /// Клетка `cell` только что стала непроходимой: исправляет точки
    /// запросов (`wreck.rs`) и начинает поиск заново. Начатый поиск мог
    /// уже пройти через неё.
    pub fn clear_cell(&mut self, map: &Map, cell: CellCoord) {
        self.active = None;
        for waiting in &mut self.requests {
            match waiting {
                Waiting::Unit(request) => {
                    // Цель и остаток пути это один путь, разрезанный
                    // на части: исправляется он целиком.
                    let mut path = vec![request.target];
                    path.append(&mut request.after);
                    clear_path(map, cell, &mut path);
                    request.target = path.remove(0);
                    request.after = path;
                }
                Waiting::Group(group) => {
                    move_aside(map, cell, &mut group.target);
                    for member in &mut group.members {
                        move_aside(map, cell, &mut member.place);
                    }
                }
            }
        }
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
        for waiting in requests {
            // Номер варианта это часть формата хеша, как у команд.
            match waiting {
                Waiting::Unit(request) => {
                    hasher.write_u8(0);
                    let PathRequest {
                        unit,
                        target,
                        after,
                    } = request;
                    let UnitId { index, generation } = *unit;
                    let Vec2Fixed { x, y } = *target;
                    hasher.write_u32(index);
                    hasher.write_u32(generation);
                    hasher.write_i64(x.raw());
                    hasher.write_i64(y.raw());
                    // Сначала число точек, как у пути юнита.
                    let after_count = match u64::try_from(after.len()) {
                        Ok(count) => count,
                        Err(_) => panic!("PathQueue: point count does not fit in u64"),
                    };
                    hasher.write_u64(after_count);
                    for point in after {
                        let Vec2Fixed { x, y } = *point;
                        hasher.write_i64(x.raw());
                        hasher.write_i64(y.raw());
                    }
                }
                Waiting::Group(group) => {
                    hasher.write_u8(1);
                    group.hash_into(hasher);
                }
            }
        }

        // Начатый поиск: старт, цель и сколько клеток раскрыто.
        // Остальное его состояние из этого однозначно следует
        // (см. начало файла). Вид работы не пишется: он тот же, что
        // у первого запроса.
        match active {
            Some(ActiveSearch::Unit(search)) => {
                hasher.write_bool(true);
                let CellCoord { x, y } = search.start();
                hasher.write_u32(x);
                hasher.write_u32(y);
                let CellCoord { x, y } = search.goal();
                hasher.write_u32(x);
                hasher.write_u32(y);
                hasher.write_u32(search.expanded());
            }
            Some(ActiveSearch::Group(work)) => {
                hasher.write_bool(true);
                work.hash_into(hasher);
            }
            None => hasher.write_bool(false),
        }
    }

    /// Проверяет правила очереди. Нарушение это паника.
    pub fn check_invariants(&self, map: &Map) {
        for waiting in &self.requests {
            if let Waiting::Group(group) = waiting
                && group.members.is_empty()
            {
                panic!("PathQueue: a group request without units");
            }
        }

        // Каждая пара ждущих юнитов сравнивается один раз. Их бывает
        // не больше, чем юнитов, а проверка идёт только в отладочной
        // сборке.
        let units = self.waiting_units();
        for (index, unit) in units.iter().enumerate() {
            for later in &units[index + 1..] {
                if later == unit {
                    panic!("PathQueue: two requests for one unit {unit:?}");
                }
            }
        }

        match (&self.active, self.requests.first()) {
            (None, _)
            | (Some(ActiveSearch::Unit(_)), Some(Waiting::Unit(_)))
            | (Some(ActiveSearch::Group(_)), Some(Waiting::Group(_))) => {}
            (Some(_), None) => {
                panic!("PathQueue: a search is in progress but the queue is empty")
            }
            (Some(ActiveSearch::Unit(_)), Some(Waiting::Group(_)))
            | (Some(ActiveSearch::Group(_)), Some(Waiting::Unit(_))) => {
                panic!("PathQueue: the search in progress is not of the kind of the first request")
            }
        }

        if let Some(expanded) = self.active_search_expanded() {
            let cell_count = map.size_x() * map.size_y();
            if expanded > cell_count {
                panic!(
                    "PathQueue: the search expanded {expanded} cells, \
                     the map has only {cell_count}"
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
    process_with_limits(world, budget, GROUP_PATHS_PER_TICK);
}

/// То же с обоими пределами: не больше `cells` раскрытых клеток
/// и не больше `group_paths` юнитов, получивших путь в группах.
pub fn process_with_limits(world: &mut World, cells: u32, group_paths: u32) {
    let mut cells_left = cells;
    let mut paths_left = group_paths;

    loop {
        let served = match world.path_queue.requests.first() {
            Some(Waiting::Unit(request)) => {
                // `clone`: дальше очередь меняется, и ссылку в неё держать
                // нельзя. Список внутри почти всегда пуст.
                let request = request.clone();
                serve_unit(world, request, &mut cells_left)
            }
            Some(Waiting::Group(_)) => serve_group(world, &mut cells_left, &mut paths_left),
            // Очередь пуста: работы нет.
            None => return,
        };
        match served {
            Served::Done => {}
            Served::LimitReached => return,
        }
    }
}

/// Обслуживает личный запрос, первый в очереди.
fn serve_unit(world: &mut World, request: PathRequest, cells_left: &mut u32) -> Served {
    let unit = match world.units.get_mut(request.unit) {
        Some(unit) => unit,
        None => {
            // Юнита уже нет: он погиб, пока запрос ждал. Это обычный
            // случай, запрос выбрасывается.
            world.path_queue.remove(0);
            return Served::Done;
        }
    };

    if world.path_queue.active.is_none() {
        let start = world.map.cell_at(unit.position);
        let goal = world.map.cell_at(request.target);
        match (start, goal) {
            (Some(start), Some(goal)) => {
                let search = PathSearch::new(&world.map, start, goal);
                world.path_queue.active = Some(ActiveSearch::Unit(search));
            }
            (None, _) | (_, None) => {
                // Вне карты сетки нет: юнит идёт по прямой
                // (временное правило, см. `unit_path.rs`).
                // Искать нечего, бюджет не тратится.
                unit.path = vec![request.target];
                unit.path.extend(request.after);
                world.path_queue.remove(0);
                return Served::Done;
            }
        }
    }
    let search = match &mut world.path_queue.active {
        Some(ActiveSearch::Unit(search)) => search,
        Some(ActiveSearch::Group(_)) | None => {
            panic!("serve_unit: the first request has no unit search")
        }
    };

    let expanded_before = search.expanded();
    let step = search.advance(&world.map, *cells_left);
    *cells_left -= search.expanded() - expanded_before;

    match step {
        SearchStep::Found(cells) => {
            let path = points_from_cells(&world.map, &cells, request.target);
            unit.path = connect_ends(&world.map, unit.position, path);
            // `extend` дописывает в конец все точки другого списка.
            unit.path.extend(request.after);
            world.path_queue.remove(0);
            Served::Done
        }
        SearchStep::NoPath => {
            // Цель в стене или до неё не дойти. Юнит остаётся
            // стоять: путь у него уже очищен приказом
            // или запросом обхода.
            match unit.state {
                // Приказ не выполнить: место юнита теперь здесь.
                UnitState::Moving
                | UnitState::AttackMoving
                | UnitState::Attacking { .. }
                | UnitState::TakingCover { .. } => {
                    unit.stand_here();
                }
                // Пост не забыт: юнит попробует вернуться снова.
                UnitState::Returning { post } | UnitState::Standing { post } => {
                    unit.state = UnitState::Standing { post };
                }
            }
            world.path_queue.remove(0);
            Served::Done
        }
        // Бюджет тика кончился. Поиск остаётся начатым и продолжится
        // в следующем тике.
        SearchStep::NotFinished => Served::LimitReached,
    }
}

/// Обслуживает групповой запрос, первый в очереди: ведёт поиск, а когда
/// он окончен, раздаёт пути.
fn serve_group(world: &mut World, cells_left: &mut u32, paths_left: &mut u32) -> Served {
    // Отдельные ссылки на части очереди: запрос и работа по нему нужны
    // одновременно, и компилятор должен видеть, что это разные поля.
    let PathQueue { requests, active } = &mut world.path_queue;
    let group = match requests.first_mut() {
        Some(Waiting::Group(group)) => group,
        Some(Waiting::Unit(_)) | None => {
            panic!("serve_group: the first request is not a group")
        }
    };
    if active.is_none() {
        let work = GroupWork::new(&world.map, &world.units, group);
        *active = Some(ActiveSearch::Group(work));
    }
    let work = match active {
        Some(ActiveSearch::Group(work)) => work,
        Some(ActiveSearch::Unit(_)) | None => {
            panic!("serve_group: the first request has no group search")
        }
    };

    if !work.advance(&world.map, cells_left) {
        return Served::LimitReached;
    }
    let left_without_path = work.hand_out(&world.map, &mut world.units, group, paths_left);

    let served = if group.members.is_empty() {
        world.path_queue.remove(0);
        Served::Done
    } else {
        Served::LimitReached
    };
    // Кому групповой путь не достался, тот ищет сам, в конце очереди.
    for request in left_without_path {
        world.path_queue.add(request);
    }
    served
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{Command, apply_commands};
    use crate::group_request::GroupMember;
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
            &[Waiting::Unit(PathRequest {
                unit: id,
                target: point(11, 1),
                after: Vec::new(),
            })]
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
        assert_eq!(
            world.path_queue.requests(),
            &[Waiting::Unit(PathRequest {
                unit: second,
                target: point(11, 5),
                after: Vec::new(),
            })]
        );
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
            &[Waiting::Unit(PathRequest {
                unit: id,
                target: point(1, 11),
                after: Vec::new(),
            })]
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

        assert_eq!(world.path_queue.waiting_units(), vec![first, third, second]);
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
            after: Vec::new(),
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
    fn hash_depends_on_the_points_after_the_target() {
        let world_with = |after: Vec<Vec2Fixed>| {
            let mut world = open_world();
            let unit = world.units.spawn(point(1, 1));
            world.path_queue.add(PathRequest {
                unit,
                target: point(11, 1),
                after,
            });
            world
        };
        let empty = world_with(Vec::new());
        let one = world_with(vec![point(11, 5)]);
        let other = world_with(vec![point(11, 7)]);
        assert_ne!(empty.hash(), one.hash());
        assert_ne!(one.hash(), other.hash());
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
            after: Vec::new(),
        };
        // В обход `add`: он бы убрал первый запрос.
        world
            .path_queue
            .requests
            .push(Waiting::Unit(request.clone()));
        world.path_queue.requests.push(Waiting::Unit(request));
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

    /// Запрос на группу из юнитов с местами; точка поиска `target`.
    fn group(target: Vec2Fixed, members: &[(UnitId, Vec2Fixed)]) -> GroupRequest {
        let mut list = Vec::new();
        for (unit, place) in members {
            list.push(GroupMember {
                unit: *unit,
                place: *place,
            });
        }
        GroupRequest {
            target,
            members: list,
        }
    }

    #[test]
    fn unit_and_group_requests_are_served_in_the_order_they_came() {
        let mut world = open_world();
        let first = world.units.spawn(point(1, 1));
        let grouped = world.units.spawn(point(1, 5));
        let last = world.units.spawn(point(1, 9));
        order(&mut world, first, point(11, 1));
        world
            .path_queue
            .add_group(group(point(11, 5), &[(grouped, point(11, 5))]));
        order(&mut world, last, point(11, 9));

        // Каждому нужно шесть клеток. Остаток бюджета первого тратит
        // группа, остаток группы третий.
        process_with_budget(&mut world, 8);
        assert_eq!(path_of(&world, first), vec![point(11, 1)]);
        assert_eq!(path_of(&world, grouped), Vec::new());
        assert_eq!(world.path_queue.active_search_expanded(), Some(2));

        process_with_budget(&mut world, 5);
        assert_eq!(path_of(&world, grouped), vec![point(11, 5)]);
        assert_eq!(path_of(&world, last), Vec::new());
        assert_eq!(world.path_queue.active_search_expanded(), Some(1));

        process_with_budget(&mut world, 5);
        assert_eq!(path_of(&world, last), vec![point(11, 9)]);
        assert!(world.path_queue.is_empty());
    }

    #[test]
    fn group_without_units_is_not_queued() {
        let mut world = open_world();
        world.path_queue.add_group(group(point(5, 5), &[]));
        assert!(world.path_queue.is_empty());
    }

    #[test]
    #[should_panic(expected = "two requests for one unit")]
    fn unit_in_a_group_and_in_its_own_request_breaks_the_invariants() {
        let mut world = open_world();
        let id = world.units.spawn(point(1, 1));
        order(&mut world, id, point(11, 1));
        // В обход `add_group`: он убрал бы личный запрос.
        world
            .path_queue
            .requests
            .push(Waiting::Group(group(point(5, 5), &[(id, point(5, 5))])));
        check_invariants(&world);
    }

    #[test]
    #[should_panic(expected = "a group request without units")]
    fn empty_group_breaks_the_invariants() {
        let mut world = open_world();
        world
            .path_queue
            .requests
            .push(Waiting::Group(group(point(5, 5), &[])));
        check_invariants(&world);
    }

    #[test]
    #[should_panic(expected = "not of the kind of the first request")]
    fn search_of_the_wrong_kind_breaks_the_invariants() {
        let mut world = world_with_a_search(point(11, 1), 2);
        let other = world.units.spawn(point(1, 5));
        world.path_queue.requests[0] = Waiting::Group(group(point(5, 5), &[(other, point(5, 5))]));
        check_invariants(&world);
    }
}
