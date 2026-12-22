//! FreeRTOS, also the version of Espressif for two cores.

use std::collections::BTreeMap;

use api::{Object, ObjectKind, Thread, ThreadState, Timer, Waiter};
use probe::Architecture;

use super::{Found, MOST, Reader, object, saved, stack};
use crate::{Result, error};

/// Fills each new stack.
const PATTERN: u8 = 0xA5;
/// Marks the part before a piece of memory from the heap as used.
const USED: u32 = 1 << 31;

pub(super) fn threads(reader: &mut Reader) -> Result<Vec<Found>> {
    let running = running(reader);
    if running.is_empty() {
        return error("FreeRTOS has not started yet");
    }
    let Some(lists) = lists(reader) else {
        return error("the program has no description of the variables of FreeRTOS");
    };
    let mut tasks: Vec<(u32, ThreadState)> = Vec::new();
    for (list, state) in lists {
        for task in owners(list, reader) {
            if !tasks.iter().any(|(known, _)| *known == task) {
                tasks.push((task, state));
            }
        }
    }
    for task in &running {
        if !tasks.iter().any(|(known, _)| known == task) {
            tasks.push((*task, ThreadState::Running));
        }
    }
    tasks.truncate(MOST);
    let mut found: Vec<_> = tasks
        .into_iter()
        .filter_map(|(task, state)| {
            let core = running.iter().position(|known| *known == task);
            describe(task, state, core, running.len() > 1, reader)
        })
        .collect();
    found.sort_by(|a, b| {
        let key = |one: &Found| (-one.thread.priority, one.thread.name.clone(), one.thread.id);
        key(a).cmp(&key(b))
    });
    Ok(found)
}

/// The task of each core.
fn running(reader: &mut Reader) -> Vec<u32> {
    if let Some(task) = reader.pointer("pxCurrentTCB") {
        return if task == 0 { Vec::new() } else { vec![task] };
    }
    let tasks = (0..2).map_while(|core| reader.pointer(&format!("pxCurrentTCBs[{core}]")));
    tasks.take_while(|task| *task != 0).collect()
}

/// Addresses of the lists, with the state of the tasks in them.
fn lists(reader: &mut Reader) -> Option<Vec<(u32, ThreadState)>> {
    let size = reader.size("pxReadyTasksLists[0]")?;
    let count = reader.size("pxReadyTasksLists")? / size.max(1);
    let first = reader.address("pxReadyTasksLists")?;
    let ready = (0..count).rev().map(|index| first + index * size);
    let mut lists: Vec<_> = ready.map(|list| (list, ThreadState::Ready)).collect();
    for (name, state) in [
        ("xPendingReadyList", ThreadState::Ready),
        ("xPendingReadyList[0]", ThreadState::Ready),
        ("xPendingReadyList[1]", ThreadState::Ready),
        ("xSuspendedTaskList", ThreadState::Suspended),
        ("xTasksWaitingTermination", ThreadState::Ended),
        ("xDelayedTaskList1", ThreadState::Sleeping),
        ("xDelayedTaskList2", ThreadState::Sleeping),
    ] {
        // An array has the address of its first element.
        if let Some(list) = reader.address(name)
            && !lists.iter().any(|(known, _)| *known == list)
        {
            lists.push((list, state));
        }
    }
    Some(lists)
}

/// The tasks in a list.
fn owners(list: u32, reader: &mut Reader) -> Vec<u32> {
    let list = format!("((List_t *){list:#x})");
    let count = reader.number(&format!("{list}->uxNumberOfItems"));
    let count = count.unwrap_or(0).clamp(0, MOST as i64);
    let mut item = reader.pointer(&format!("{list}->xListEnd.pxNext"));
    let mut tasks = Vec::new();
    for _ in 0..count {
        let Some(at) = item.filter(|at| *at != 0) else {
            break;
        };
        let at = format!("((ListItem_t *){at:#x})");
        if let Some(task) = reader.pointer(&format!("{at}->pvOwner"))
            && task != 0
        {
            tasks.push(task);
        }
        item = reader.pointer(&format!("{at}->pxNext"));
    }
    tasks
}

fn describe(
    id: u32,
    state: ThreadState,
    core: Option<usize>,
    several: bool,
    reader: &mut Reader,
) -> Option<Found> {
    let task = format!("((TCB_t *){id:#x})");
    let start = reader.pointer(&format!("{task}->pxStack"))?;
    let top = reader.pointer(&format!("{task}->pxTopOfStack"))?;
    // Tasks that wait for an event have an entry in its list too.
    let waits = ["pvContainer", "pxContainer"].iter().any(|name| {
        let list = reader.pointer(&format!("{task}->xEventListItem.{name}"));
        list.is_some_and(|list| list != 0)
    });
    let notified = reader.number(&format!("{task}->ucNotifyState[0]"));
    let state = match state {
        _ if core.is_some() => ThreadState::Running,
        ThreadState::Suspended | ThreadState::Sleeping if waits || notified == Some(1) => {
            ThreadState::Waiting
        }
        state => state,
    };
    let size = size(&task, start, top, reader);
    let is_m33 = reader.core.architecture == Architecture::Arm && reader.core.is_mainline_v8();
    Some(Found {
        thread: Thread {
            id,
            name: reader
                .text(&format!("{task}->pcTaskName"))
                .unwrap_or_else(|| format!("{id:#010x}")),
            state,
            core: core.filter(|_| several).map(|core| core as u32),
            priority: reader.number(&format!("{task}->uxPriority")).unwrap_or(0) as i32,
            stack: size.map(|size| stack(start, size)),
            frame: 0,
            function: None,
            location: None,
        },
        pattern: Some(PATTERN),
        saved: saved::freertos(top, is_m33, reader),
    })
}

/// FreeRTOS knows only the lowest address of a stack, unless it was asked to
/// remember the other end.
fn size(task: &str, start: u32, top: u32, reader: &mut Reader) -> Option<u32> {
    let size = match reader.pointer(&format!("{task}->pxEndOfStack")) {
        // The highest address, which is a multiple of 8 or 16.
        Some(end) => end.checked_sub(start)?.next_multiple_of(4) + 4,
        None => {
            // The heap writes the size of each piece before it.
            reader.program.type_by_name("BlockLink_t")?;
            let size = reader.word(start.checked_sub(4)?)?;
            (size & USED != 0).then(|| (size & !USED).saturating_sub(8))?
        }
    };
    let fits = (16..=1 << 24).contains(&size) && (start..=start + size).contains(&top);
    fits.then_some(size)
}

const QUEUE: &str = "QueueDefinition";
const TIMER: &str = "tmrTimerControl";
const EVENTS: &str = "EventGroupDef_t";

/// FreeRTOS has no list of its objects. They are found in the variables of the
/// program, in the registry for names, and through the tasks that wait.
pub(super) fn objects(reader: &mut Reader) -> Vec<Object> {
    let (mut queues, mut events, mut timers) = <(Handles, Handles, Handles)>::default();
    for one in reader.program.instances(&[QUEUE, TIMER, EVENTS]) {
        let id = match one.is_pointer {
            true => reader.word(one.address).unwrap_or(0),
            false => one.address,
        };
        let handles = match one.structure.as_str() {
            QUEUE => &mut queues,
            TIMER => &mut timers,
            _ => &mut events,
        };
        if id != 0 {
            handles.entry(id).or_insert(Some(one.name));
        }
    }
    let names = registry(reader);
    for id in names.keys() {
        queues.entry(*id).or_insert(None);
    }
    for list in waited_for(reader) {
        for member in ["xTasksWaitingToSend", "xTasksWaitingToReceive"] {
            if let Some(id) = around(list, QUEUE, member, reader)
                && is_queue(id, reader)
            {
                queues.entry(id).or_insert(None);
            }
        }
        if let Some(id) = around(list, EVENTS, "xTasksWaitingForBits", reader)
            && is_list(list, reader)
            && !queues.keys().any(|queue| contains(*queue, list, reader))
        {
            events.entry(id).or_insert(None);
        }
    }
    for id in active_timers(reader) {
        timers.entry(id).or_insert(None);
    }
    let mut objects = Vec::new();
    for (id, variable) in queues.into_iter().take(MOST) {
        let name = names.get(&id).cloned().or(variable);
        objects.extend(queue(id, name, reader));
    }
    for (id, name) in events.into_iter().take(MOST) {
        objects.extend(event_group(id, name, reader));
    }
    for (id, variable) in timers.into_iter().take(MOST) {
        objects.extend(timer(id, variable, reader));
    }
    objects
}

/// Objects by their address, with their variables.
type Handles = BTreeMap<u32, Option<String>>;

/// Names given with `vQueueAddToRegistry`.
fn registry(reader: &mut Reader) -> BTreeMap<u32, String> {
    let mut names = BTreeMap::new();
    let one = reader.size("xQueueRegistry[0]").unwrap_or(0).max(1);
    let count = reader.size("xQueueRegistry").unwrap_or(0) / one;
    for index in 0..count.min(MOST as u32) {
        let entry = format!("xQueueRegistry[{index}]");
        let id = reader.pointer(&format!("{entry}.xHandle")).unwrap_or(0);
        if let Some(name) = reader.text_at(&format!("{entry}.pcQueueName"))
            && id != 0
        {
            names.insert(id, name);
        }
    }
    names
}

/// The lists for events in which tasks wait.
fn waited_for(reader: &mut Reader) -> Vec<u32> {
    let lists = lists(reader).unwrap_or_default();
    let mut found = Vec::new();
    for (list, _) in lists {
        for task in owners(list, reader) {
            let item = format!("((TCB_t *){task:#x})->xEventListItem");
            let list = ["pvContainer", "pxContainer"]
                .iter()
                .find_map(|name| reader.pointer(&format!("{item}.{name}")));
            found.extend(list.filter(|list| *list != 0));
        }
    }
    found.sort_unstable();
    found.dedup();
    found
}

/// The structure that has this list as a member.
fn around(list: u32, structure: &str, member: &str, reader: &mut Reader) -> Option<u32> {
    let offset = reader.address(&format!("((struct {structure} *)0)->{member}"))?;
    list.checked_sub(offset)
}

fn contains(queue: u32, list: u32, reader: &mut Reader) -> bool {
    let size = reader.size(&format!("*((struct {QUEUE} *){queue:#x})"));
    size.is_some_and(|size| (queue..queue + size).contains(&list))
}

/// The end of each list has the highest possible value.
fn is_list(list: u32, reader: &mut Reader) -> bool {
    let end = reader.unsigned(&format!("((List_t *){list:#x})->xListEnd.xItemValue"));
    matches!(end, Some(0xFFFF_FFFF | 0xFFFF))
}

/// A handle can still have any content before the program creates the object.
fn is_queue(id: u32, reader: &mut Reader) -> bool {
    let queue = format!("((struct {QUEUE} *){id:#x})");
    let lists = ["xTasksWaitingToSend", "xTasksWaitingToReceive"];
    let are_lists = lists.iter().all(|name| {
        let list = reader.address(&format!("{queue}->{name}"));
        list.is_some_and(|list| is_list(list, reader))
    });
    let count = reader.unsigned(&format!("{queue}->uxMessagesWaiting"));
    let most = reader.unsigned(&format!("{queue}->uxLength"));
    are_lists && most > Some(0) && count <= most
}

fn queue(id: u32, name: Option<String>, reader: &mut Reader) -> Option<Object> {
    if !is_queue(id, reader) {
        return None;
    }
    let queue = format!("((struct {QUEUE} *){id:#x})");
    let count = reader.unsigned(&format!("{queue}->uxMessagesWaiting"));
    let most = reader.unsigned(&format!("{queue}->uxLength"));
    // Semaphores are queues of messages without content, and mutexes are those
    // without a start.
    let has_content = reader.number(&format!("{queue}->uxItemSize")) != Some(0);
    let is_mutex = reader.pointer(&format!("{queue}->pcHead")) == Some(0);
    let kind = match (has_content, is_mutex) {
        (true, _) => ObjectKind::Queue,
        (false, true) => ObjectKind::Mutex,
        (false, false) => ObjectKind::Semaphore,
    };
    let mut object = object(id, kind, name);
    if kind == ObjectKind::Mutex {
        let part = format!("{queue}->u.xSemaphore");
        let owner = reader.pointer(&format!("{part}.xMutexHolder"));
        let owner = owner.filter(|owner| *owner != 0 && count == Some(0));
        let calls = reader.unsigned(&format!("{part}.uxRecursiveCallCount"));
        object.owner = owner.map(|owner| reader.thread_name(owner));
        // Only recursive ones count.
        object.count = Some(owner.map_or(0, |_| calls.unwrap_or(1).max(1)));
    } else {
        (object.count, object.most) = (count, most);
    }
    for (member, sends) in [
        ("xTasksWaitingToReceive", false),
        ("xTasksWaitingToSend", true),
    ] {
        let list = reader.address(&format!("{queue}->{member}"));
        object.waiting.extend(waiters(list, sends, reader));
    }
    Some(object)
}

fn waiters(list: Option<u32>, sends: bool, reader: &mut Reader) -> Vec<Waiter> {
    let tasks = list.map(|list| owners(list, reader)).unwrap_or_default();
    let waiter = |thread| Waiter {
        thread,
        name: reader.thread_name(thread),
        sends,
    };
    tasks.into_iter().map(waiter).collect()
}

fn event_group(id: u32, name: Option<String>, reader: &mut Reader) -> Option<Object> {
    let group = format!("((struct {EVENTS} *){id:#x})");
    let list = reader.address(&format!("{group}->xTasksWaitingForBits"));
    let list = list.filter(|list| is_list(*list, reader))?;
    let mut object = object(id, ObjectKind::Events, name);
    object.bits = reader.unsigned(&format!("{group}->uxEventBits"));
    object.waiting = waiters(Some(list), false, reader);
    Some(object)
}

fn active_timers(reader: &mut Reader) -> Vec<u32> {
    let lists = ["xActiveTimerList1", "xActiveTimerList2"];
    let lists = lists.map(|name| reader.address(name));
    let timers = lists.into_iter().flatten();
    timers.flat_map(|list| owners(list, reader)).collect()
}

fn timer(id: u32, variable: Option<String>, reader: &mut Reader) -> Option<Object> {
    let timer = format!("((struct {TIMER} *){id:#x})");
    let function = reader.function(&format!("{timer}->pxCallbackFunction"))?;
    let period = reader.unsigned(&format!("{timer}->xTimerPeriodInTicks"))?;
    let active = active_timers(reader).contains(&id);
    let end = reader.unsigned(&format!("{timer}->xTimerListItem.xItemValue"));
    let now = reader.unsigned("xTickCount");
    let name = reader.text_at(&format!("{timer}->pcTimerName"));
    // Before version 10.2 it had a member of its own.
    let repeats = match reader.number(&format!("{timer}->ucStatus")) {
        Some(status) => status & 4 != 0,
        None => reader.number(&format!("{timer}->uxAutoReload")) != Some(0),
    };
    let mut object = object(id, ObjectKind::Timer, name.or(variable));
    object.timer = Some(Timer {
        active,
        period: repeats.then_some(period),
        // A stop in the middle of a tick can be just behind the end.
        left: end.zip(now).filter(|_| active).map(|(end, now)| {
            let left = end.wrapping_sub(now);
            if left > period { 0 } else { left }
        }),
        function: Some(function),
    });
    Some(object)
}
