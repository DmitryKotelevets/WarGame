//! Замер ожидания пути на больших картах (шаг 6.8).
//!
//! Запуск: `cargo bench -p sim --bench big_map`.
//!
//! Вопрос, на который отвечает файл: нужен ли flow field. Время тика
//! поиск пути не раздувает: за тик раскрывается не больше
//! `PATH_CELLS_PER_TICK` клеток на все запросы вместе. Зато растёт
//! ожидание: группа получила приказ, а последний её юнит стоит, пока
//! до его запроса не дойдёт очередь. Замер `tick.rs` сделан на карте
//! 64 на 64 клетки, там это 9 тиков. Здесь то же самое на картах 128,
//! 256 и 512 клеток с группами 50, 300 и 1000 юнитов.
//!
//! Карты строятся кодом, три рисунка:
//!
//! - `flat`: ровное поле. Лучший случай: поиск идёт почти по прямой.
//! - `walls`: две стены поперёк всей карты. В ближней к группе два
//!   прохода (в четверти и в трёх четвертях ширины), в дальней один
//!   посередине. Обычный случай: путь с двумя объездами.
//! - `pocket`: точка приказа внутри П-образной стены, открытой
//!   в дальнюю от группы сторону. Худший случай для A*: поиск тянется
//!   к цели по прямой, упирается в стену и заливает всё поле перед ней,
//!   пока не найдёт обход.
//!
//! Группа стоит блоком у южного края карты, точка приказа у северного.
//!
//! Главный результат это число тиков ожидания. Оно точное и на любой
//! машине одно и то же: симуляция детерминирована. Время тика рядом
//! с ним это один прогон без статистики, как строка `profile`
//! в `tick.rs`. В это время входит и движение тех юнитов, которые путь
//! уже получили и поехали. Criterion меряет один случай, главный:
//! карта 256, стены, 300 юнитов.
//!
//! Это не тест: в `scripts/check.sh` и CI файл не входит, запускается
//! руками. `spawn_block` повторяет функцию из `tick.rs`: общий модуль
//! для двух файлов замера пока не заведён.

use criterion::{BatchSize, Criterion, Throughput, criterion_group, criterion_main};
use sim::command::Command;
use sim::formation::formation_points;
use sim::map::{CELL_SIZE, CellCoord, Map};
use sim::path_queue::PATH_CELLS_PER_TICK;
use sim::pathfinding::{PathSearch, SearchStep};
use sim::tick::Tick;
use sim::unit::UnitKind;
use sim::vec2::Vec2Fixed;
use sim::world::World;
use std::time::{Duration, Instant};

/// Размеры карт, сторона в клетках. Клетка это 2 метра: 256, 512
/// и 1024 метра.
const SIZES: [u32; 3] = [128, 256, 512];

/// Размеры групп. 300 это цель вехи 6, 1000 это запас сверх неё.
const GROUPS: [usize; 3] = [50, 300, 1000];

/// Расстояние между соседями в стартовом блоке, в метрах.
const BLOCK_STEP: i32 = 3;

/// От южного края карты до нижнего ряда блока, в метрах.
const BLOCK_FROM_SOUTH: i32 = 8;

/// От точки приказа до северного края карты, в метрах. Строй тысячи
/// юнитов это квадрат 33 на 33 места с шагом 2,5 м: от центра до края
/// 40 метров, и до края карты остаётся ещё 20.
const TARGET_FROM_NORTH: i32 = 60;

/// Ширина прохода в стене, в клетках. С размером карты не растёт:
/// ворота на большой карте не шире ворот на маленькой.
const GAP: u32 = 4;

/// От верха боковых стен «кармана» до северного края карты, в клетках:
/// через эту полосу группа объезжает стену.
const POCKET_FROM_NORTH: u32 = 10;

/// Сторож от вечного цикла: столько тиков не ждёт ни один случай.
const TICK_LIMIT: u32 = 1_000_000;

/// Сид мира. В этих прогонах случайность не используется.
const SEED: u64 = 68;

/// Рисунок препятствий на карте.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Layout {
    Flat,
    Walls,
    Pocket,
}

const LAYOUTS: [Layout; 3] = [Layout::Flat, Layout::Walls, Layout::Pocket];

fn layout_name(layout: Layout) -> &'static str {
    match layout {
        Layout::Flat => "flat",
        Layout::Walls => "walls",
        Layout::Pocket => "pocket",
    }
}

/// Делает непроходимым прямоугольник клеток; обе границы входят.
fn block_cells(map: &mut Map, x_from: u32, x_to: u32, y_from: u32, y_to: u32) {
    for y in y_from..=y_to {
        for x in x_from..=x_to {
            map.set_passable(CellCoord { x, y }, false);
        }
    }
}

/// Квадратная карта со стороной `size` клеток. Места стен заданы
/// долями стороны, поэтому рисунок на всех размерах один и тот же.
fn build_map(size: u32, layout: Layout) -> Map {
    let mut map = Map::new(size, size);
    match layout {
        Layout::Flat => {}
        Layout::Walls => {
            // Ближняя к группе стена: проходы в четверти и в трёх
            // четвертях ширины. Группа стоит посередине и должна
            // разъехаться в стороны.
            let near = size * 2 / 5;
            block_cells(&mut map, 0, size / 4 - 1, near, near);
            block_cells(&mut map, size / 4 + GAP, size * 3 / 4 - 1, near, near);
            block_cells(&mut map, size * 3 / 4 + GAP, size - 1, near, near);
            // Дальняя стена: один проход посередине, обратно к центру.
            let far = size * 3 / 5;
            block_cells(&mut map, 0, size / 2 - 1, far, far);
            block_cells(&mut map, size / 2 + GAP, size - 1, far, far);
        }
        Layout::Pocket => {
            // Буква П, перевёрнутая открытой стороной на север: дно
            // между группой и точкой приказа, две боковые стены.
            let bottom = size * 3 / 5;
            let top = size - POCKET_FROM_NORTH;
            let west = size / 4;
            let east = size * 3 / 4;
            block_cells(&mut map, west, east, bottom, bottom);
            block_cells(&mut map, west, west, bottom, top);
            block_cells(&mut map, east, east, bottom, top);
        }
    }
    map
}

/// Сторона карты в метрах.
fn side_meters(size: u32) -> i32 {
    i32::try_from(size).expect("the map size must fit in i32") * CELL_SIZE
}

/// Точка приказа: посередине по x, у северного края.
fn target_point(size: u32) -> Vec2Fixed {
    let side = side_meters(size);
    Vec2Fixed::from_ints(side / 2, side - TARGET_FROM_NORTH)
}

/// Стартовый блок для группы: сколько столбцов и рядов.
fn block_shape(count: usize) -> (i32, i32) {
    match count {
        50 => (10, 5),
        300 => (30, 10),
        1000 => (50, 20),
        _ => panic!("block_shape: no block for a group of {count}"),
    }
}

/// Ставит блок юнитов: `columns` на `rows`, левый нижний в точке
/// (`corner_x`, `corner_y`). Виды чередуются: пехота, техника.
fn spawn_block(world: &mut World, corner_x: i32, corner_y: i32, columns: i32, rows: i32) {
    let mut number = 0;
    for row in 0..rows {
        for column in 0..columns {
            let position =
                Vec2Fixed::from_ints(corner_x + column * BLOCK_STEP, corner_y + row * BLOCK_STEP);
            let cell = world
                .map
                .cell_at(position)
                .expect("the block must be inside the map");
            assert!(
                world.map.is_passable(cell),
                "the block must not stand in a wall: {position:?}"
            );
            let kind = if number % 2 == 0 {
                UnitKind::Infantry
            } else {
                UnitKind::Vehicle
            };
            world.units.spawn_kind(position, kind);
            number += 1;
        }
    }
}

/// Мир одного случая: карта, блок из `count` юнитов у южного края
/// посередине и групповой приказ на тик 0 в точку у северного края.
fn group_world(size: u32, layout: Layout, count: usize) -> World {
    let mut world = World::new(SEED, build_map(size, layout));
    let (columns, rows) = block_shape(count);
    let block_width = (columns - 1) * BLOCK_STEP;
    let corner_x = (side_meters(size) - block_width) / 2;
    spawn_block(&mut world, corner_x, BLOCK_FROM_SOUTH, columns, rows);
    assert_eq!(world.units.len(), count);

    let units = world.units.iter().map(|unit| unit.id).collect();
    world.schedule_command(
        Tick::ZERO,
        Command::MoveGroup {
            units,
            target: target_point(size),
        },
    );
    world
}

/// Один поиск пути без мира и очереди: от середины нижнего ряда блока
/// до точки приказа. Отвечает, сколько клеток в пути и сколько клеток
/// поиск раскрыл. Заодно проверяет, что на карте вообще есть дорога.
fn single_search(size: u32, layout: Layout) -> (usize, u32) {
    let map = build_map(size, layout);
    let start_point = Vec2Fixed::from_ints(side_meters(size) / 2, BLOCK_FROM_SOUTH);
    let start = map
        .cell_at(start_point)
        .expect("the start must be inside the map");
    let goal = map
        .cell_at(target_point(size))
        .expect("the target must be inside the map");
    let mut search = PathSearch::new(&map, start, goal);
    match search.advance(&map, u32::MAX) {
        SearchStep::Found(cells) => (cells.len(), search.expanded()),
        SearchStep::NoPath => panic!("single_search: no road on {layout:?} {size}"),
        SearchStep::NotFinished => panic!("single_search: a search without a limit did not finish"),
    }
}

/// Оценка снизу для числа тиков ожидания. Поиск раскрывает клетку
/// и шагает от неё к соседям, то есть за одну клетку сдвигается
/// не больше чем на один ряд. Значит, каждому юниту нужно не меньше
/// клеток, чем рядов от него до ближнего к нему места строя.
fn lower_bound_ticks(world: &World, target: Vec2Fixed) -> u32 {
    let places = formation_points(&world.map, target, world.units.len());
    let mut nearest_row = u32::MAX;
    for place in &places {
        let cell = world
            .map
            .cell_at(*place)
            .expect("every place of the formation must be inside the map");
        nearest_row = nearest_row.min(cell.y);
    }

    let mut cells: u32 = 0;
    for unit in world.units.iter() {
        let cell = world
            .map
            .cell_at(unit.position)
            .expect("every unit must be inside the map");
        assert!(
            cell.y < nearest_row,
            "the block must be south of the formation"
        );
        cells += nearest_row - cell.y;
    }
    cells / PATH_CELLS_PER_TICK
}

/// Сколько длилось ожидание пути.
struct Wait {
    /// Тиков от приказа до пустой очереди запросов: столько ждёт
    /// последний юнит группы.
    ticks: u32,
    /// Время всех этих тиков вместе.
    total: Duration,
    /// Самый долгий тик.
    worst: Duration,
}

/// Шагает, пока очередь запросов пути не опустеет, и меряет каждый тик.
/// Первый шаг применяет приказ: до него очередь пуста.
fn measure_wait(world: &mut World) -> Wait {
    let mut wait = Wait {
        ticks: 0,
        total: Duration::ZERO,
        worst: Duration::ZERO,
    };
    loop {
        let start = Instant::now();
        world.step();
        let spent = start.elapsed();
        wait.ticks += 1;
        wait.total += spent;
        wait.worst = wait.worst.max(spent);
        if world.path_queue.is_empty() {
            return wait;
        }
        assert!(wait.ticks < TICK_LIMIT, "the path queue never became empty");
    }
}

/// Таблица одиночных поисков: по строке на карту.
fn print_single_searches() {
    println!("single search, from the block to the target:");
    println!("  map layout | path cells | expanded cells");
    for size in SIZES {
        for layout in LAYOUTS {
            let (path_cells, expanded) = single_search(size, layout);
            println!(
                "  {size:>3} {:<6} | {path_cells:>10} | {expanded:>14}",
                layout_name(layout)
            );
        }
    }
}

/// Главная таблица: по строке на карту и группу.
fn print_wait_table() {
    println!("wait for a path after a group order:");
    println!("  map layout units |  ticks  seconds | floor | cells/unit | mean us  worst us");
    for size in SIZES {
        for layout in LAYOUTS {
            for count in GROUPS {
                let mut world = group_world(size, layout, count);
                let floor = lower_bound_ticks(&world, target_point(size));
                let starts: Vec<Vec2Fixed> = world.units.iter().map(|unit| unit.position).collect();

                let wait = measure_wait(&mut world);

                // Мир тот, что задуман: никто не пропал, очередь пуста,
                // и каждый юнит либо держит путь, либо уже уехал
                // со своего места. Юнит без пути на старом месте значил
                // бы, что поиск ответил «пути нет».
                assert_eq!(world.units.len(), count);
                assert!(world.path_queue.is_empty());
                for (unit, start) in world.units.iter().zip(&starts) {
                    assert!(
                        !unit.path.is_empty() || unit.position != *start,
                        "{:?} got no path on {layout:?} {size}",
                        unit.id
                    );
                }
                assert!(wait.ticks >= floor, "the wait is below its lower bound");

                let seconds = f64::from(wait.ticks) / f64::from(sim::TICKS_PER_SECOND);
                // Сколько клеток досталось юниту в среднем. Счёт
                // по тикам: последний тик мог потратить не весь предел.
                let cells_per_unit =
                    u64::from(wait.ticks) * u64::from(PATH_CELLS_PER_TICK) / count as u64;
                let mean = wait.total / wait.ticks;
                println!(
                    "  {size:>3} {:<6} {count:>5} | {:>6} {seconds:>8.1} | {floor:>5} | {cells_per_unit:>10} | {:>7.1} {:>9.1}",
                    layout_name(layout),
                    wait.ticks,
                    mean.as_secs_f64() * 1_000_000.0,
                    wait.worst.as_secs_f64() * 1_000_000.0,
                );
            }
        }
    }
}

/// Главный случай для criterion: карта 256, стены, 300 юнитов.
fn main_case_world() -> World {
    group_world(256, Layout::Walls, 300)
}

fn bench_big_map(criterion: &mut Criterion) {
    print_single_searches();
    print_wait_table();

    // Число тиков ожидания одно и то же в каждом прогоне: симуляция
    // детерминирована.
    let wait_ticks = measure_wait(&mut main_case_world()).ticks;

    let mut group = criterion.benchmark_group("big_map");
    group.throughput(Throughput::Elements(u64::from(wait_ticks)));
    // Прогон долгий (сотни тиков), поэтому проб меньше обычных ста.
    group.sample_size(10);
    group.bench_function("walls_256_300", |bencher| {
        bencher.iter_batched(
            main_case_world,
            |mut world| {
                for _ in 0..wait_ticks {
                    world.step();
                }
                // Мир возвращается наружу: criterion удалит его после
                // остановки часов, и удаление во время не войдёт.
                world
            },
            BatchSize::LargeInput,
        );
    });
    group.finish();
}

criterion_group!(benches, bench_big_map);
criterion_main!(benches);
