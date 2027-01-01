//! Task scheduling of the browser host: timers, `queueMicrotask`, `performance.now` and `MessageChannel`.
//! See `browser.rs` for the host design. This file owns its own state (`Sched`) and hooks into `Dom` in four places
//! only: install, roots, trace and prune.
//!
//! Model
//! - One task queue, ordered by `(due time, sequence number)`. A timer task is due at `now + delay`. A message
//!   delivery task is due at `now` when it is queued. Equal due times run in queue order. There is no OS timer,
//!   thread or server: nothing runs unless the driver calls `Browser::run_scheduled_tasks` or `advance_to`.
//! - Clock: `Monotonic` (default, `Instant`) or `Virtual` (`Browser::use_virtual_clock`). A virtual clock moves only
//!   when the driver moves it, so tests never sleep. `performance.now()` and `Event.timeStamp` read the same clock.
//!   `advance_to(t)` steps the clock to each due task in order (a task takes zero virtual time), then to `t`.
//! - The wall clock of `Date.now()` is not this clock. It counts ms since 1970 (`Browser::wall_clock`, default `SystemTime`) and
//!   has its own virtual mode (`use_virtual_wall_clock_at`). Moving one never moves the other: a timer that fires at +1000 ms
//!   of virtual scheduler time sees the same `Date.now()` as before, unless the driver also sets the wall clock.
//! - A task runs in one `host_scope` (a fresh step budget, the normal call-depth guard), then a microtask checkpoint.
//!   Microtasks that the checkpoint leaves (a `DrainJobs` cap) run first in the next pump.
//! - `run_scheduled_tasks(max)` runs at most `max` due tasks and returns. It never sleeps. `Pump::next_due` says when
//!   the driver may call again. It is separate from any navigation or network pump.
//! - A listener or callback that throws is reported (`Browser::take_reports`) and the pump goes on. Any other error
//!   (a Limit, Unsupported, a heap fault) ends the pump and is sticky: later pumps return it and run no JS.
//!
//! Timers (spec: HTML "timer initialization steps")
//! - `setTimeout`/`setInterval(callback, delay, ...args)`. The delay is WebIDL `long`: `ToInt32`, then negative is 0.
//!   So `2**31` becomes `-2**31`, which becomes 0 (the implemented delay conversion). From the 6th level of nested timers a delay
//!   below 4 ms becomes 4 ms. A timer set from a message task has level 1.
//! - Ids are numbers from 1, never reused. `clearTimeout` and `clearInterval` share the cancellation algorithm. An interval
//!   that is cleared while its callback runs is not queued again. An interval is queued again after each run, at
//!   `clock when the run started + interval`, even when its callback throws.
//! - A handler that is not a function is converted to a string at once. When the timer fires, the string runs as global code through
//!   the realm's `eval`. Extra arguments are not passed. There is no CSP check: Bare enforces no `unsafe-eval`.
//!
//! Recurring timers and the settle rule (rule: header of `browser_session.rs`). A `Timer` has `period` (the delay of an interval, or of a
//!   timeout that was set while its own callback ran; 0 if it is a one-shot or the delay is under 16 ms) and `idle` (its last run was
//!   quiet; a faster interval needs 300 ms of runs with no change at all: `FAST_QUIET_MS`). `run_task` reads `settle_mark` before a timer or a rendering step and `quiet_since` after it: DOM changes (the
//!   `revision` and `text_revision` of the document, at most 8), queued fetches, scripts and traversals (no more than before),
//!   and the count of queued tasks (no new task but the re-arm; the rendering step and a message do not count, they are judged on their
//!   own and a noisy one makes the timers be judged again). Cost: three counter reads and three borrows for each timer, frame or message. `blocks_settle(limit)` walks the queue in due order up to `limit` and answers at the first task that `Sched::skips` is false for.
//!   The detection of a re-arm is the identity of the callback object (`Sched::running`), nothing else.
//!
//! `queueMicrotask(cb)` queues a real job in the VM microtask queue (`Interp::queue_microtask`). A throw is reported
//! (event type `microtask`) and later jobs run. A Limit or Unsupported ends the checkpoint (sticky, as for Promise jobs).
//!
//! `MessageChannel` / `MessagePort` / `MessageEvent`
//! - A port is an `EventTarget` (the common listener code runs). `onmessage` (the setter also starts the port),
//!   `addEventListener('message')`, `start()`, `close()`, `postMessage(message[, transfer])`.
//! - A message is queued in the receiving port. Before `start()` it waits there. After it, each message is one task.
//!   `close()` disentangles the pair: later posts from either port are dropped (no error). Messages that were
//!   queued before the close are still delivered, to both ports (the HTML Standard queues no check on the closed
//!   state, and Node behaves the same; not checked in a browser).
//! - Payloads use structured clone, including object graphs and arrays. Functions, symbols and host objects
//!   throw `DataCloneError`.
//! - Transfer list (HTML "StructuredSerializeWithTransfer"): `postMessage(message, [items])` or `{ transfer }`, any iterable. An item is a
//!   `MessagePort` or an `ArrayBuffer`, once, not detached and not the posting port; else `DataCloneError`. A buffer moves: the receiver
//!   holds its bytes and the source is detached. A port moves: the sent object becomes a shell (no peer, no queue; `postMessage` does
//!   nothing and it cannot be sent again). A new port object takes its peer link and its queued messages. It starts disabled, and
//!   its listeners stay with the old object. The data in a message is the heap-free `State` of `browser_navigation_state.rs`, and the
//!   items go in the `moved` list of the record (`Moved::Host` holds a `Transfer`). A port in the message but not in the list is `DataCloneError`.
//! - `MessageEvent` has `data`, `origin` (empty), `lastEventId` (empty), `source` (null) and `ports` (a frozen array of the new ports
//!   of the transfer list). It is not constructible. `isTrusted` is false (the Event getter), which differs from a browser.
//! - A port can move to another page (`Dom::export_ports`; `browser_port_hub.rs`). Then the pair is split: each port has an end in the hub
//!   (`Port::me`, and `Port::remote` for the peer). A post goes to the hub as a wire, and the page that owns the peer takes it
//!   (`Dom::take_wires`). `close()` removes the end: later posts to it are dropped. A message that waited in a port when it moved goes with
//!   it, in order. If that message carried ports, it is dropped with one console warning.
//! - Deviations: `port1` and `port2` are own read-only properties of the channel, not
//!   prototype getters. A handler set with `onmessage` and an `addEventListener` with the same function count as one
//!   listener. `onmessageerror`, the `close` event and `BroadcastChannel` are absent. `window.postMessage` is in `browser_basics.rs`.
//!
//! `requestAnimationFrame` and the rendering step are in `browser_frame.rs`. `requestIdleCallback` is in `browser_idle.rs`: an idle
//! period is `Task::Idle`, queued only by a request. It runs after every task that is due, and after the frame that is queued; its
//! deadline is `min(50 ms, next task)`. `Task::IdleTimeout` runs a callback whose `timeout` passed. Not here: `setImmediate`, an `error` event or `onerror` for
//! reported exceptions, `ErrorEvent`.
//!
//! GC: timers keep their callbacks and arguments in persistent handles of `bare-js-api` (the engine roots them; a cleared or finished
//! timer drops them). A port that has queued delivery tasks is a root. So is an enabled port
//! with a peer in another page (a message can come at any time). `sched_prune` removes the end of a port that the GC drops.
//! A port keeps its peer, its queued payloads (and the new ports in them) and its listeners alive. So an unreachable channel (a cycle) is pruned,
//! with its queued messages, at the next `collect`. A parked port (`park_port`) lives only between the walk and `make_ports` of one call. Ids of ports are generation checked, so a reused slot never
//! finds the state of an old port. Events are pruned by `collect` only: collect between pumps in a long run.

use crate::eng::{Eng, Fault, Ops, Val};
use crate::browser_sources::Roots;
use crate::browser::*;
use crate::browser_navigation_state::Transfer;
use crate::browser_port_hub::Wire;
use crate::browser_scoped::*;
use bare_html::dom::NodeId;
use crate::js_limits::WallClock;
use bare_js_api::{Args, Attrs, Engine, HostFn, Iter, Local, Type};
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, VecDeque};

/// Tasks that `idle_left` visited on this thread. Tests only: they check that a live turn does not walk the tasks.
#[cfg(test)]
thread_local! { pub(crate) static IDLE_VISITS: Cell<usize> = const { Cell::new(0) }; }

/// Bounds of the scheduler. Each one is checked before the thing grows and ends with `Limit(Host(name))`.
#[derive(Clone, Copy, Debug)]
pub struct SchedLimits {
    /// Live timers (`timers`).
    pub max_timers: usize,
    /// Extra arguments of one timer (`timer-args`).
    pub max_timer_args: usize,
    /// Live message ports (`message-ports`).
    pub max_ports: usize,
    /// Queued messages in all ports (`messages`).
    pub max_queued_messages: usize,
    /// Bytes of the queued messages (`message-bytes`).
    pub max_queued_message_bytes: usize,
    /// Queued `select` event tasks of text controls (`select-tasks`).
    pub max_select_tasks: usize,
    /// Queued `selectionchange` tasks of text controls, at most one per control (`selectionchange-tasks`).
    pub max_selectionchange_tasks: usize,
    /// Queued events and steps of media elements (`media-tasks`).
    pub max_media_tasks: usize,
}

impl Default for SchedLimits {
    fn default() -> Self {
        SchedLimits { max_timers: 1 << 16, max_timer_args: 256, max_ports: 1 << 14, max_queued_messages: 1 << 16, max_queued_message_bytes: 16 << 20, max_select_tasks: 1 << 14, max_selectionchange_tasks: 1 << 14, max_media_tasks: 1 << 14 }
    }
}

/// A timer is recurring only if its delay is at least one frame. A faster one is a work loop, not a clock or a poll.
const RECURRING_MIN_MS: u32 = 16;
/// A faster `setInterval` is a poll after all when its runs changed nothing for this long (the sum of the delays, one run after the other).
const FAST_QUIET_MS: u32 = 300;
/// A run that changed something takes this much of it back: the answer of a poll to a scroll is waited for, and a text that is typed in
/// letter by letter is work until it ends.
const FAST_CHANGE_MS: u32 = 50;
/// An interval below this, the smallest delay of a nested timer, always is a work loop.
const FAST_MIN_MS: u32 = 4;
/// A run is quiet if it changes at most this many nodes, attributes or texts of the DOM.
const QUIET_CHANGES: u64 = 8;

/// What a run of a timer or a frame can leave behind: counters read before and after it.
#[derive(Clone, Copy)]
struct Mark {
    changes: u64,
    queued: usize,
    seq: u64,
}

/// `(due time as f64 bits, sequence)`. The bits of a non-negative f64 sort like the number.
pub(crate) type Key = (u64, u64);

#[derive(Debug)]
pub(crate) enum Task<E: Eng> {
    Timer(u64),
    Deliver(E::Obj),
    /// `select` event of a text control (`browser_selection.rs`).
    Select(NodeId),
    /// `selectionchange` event of a text control (`browser_selection.rs`).
    SelectionChange(NodeId),
    /// `selectionchange` event at the document, for the Range and Selection API (`browser_range.rs`). At most one is queued.
    DocSelectionChange,
    /// The rendering step: `ResizeObserver` delivery (`browser_resize.rs`). At most one is queued.
    Render,
    /// The `scroll` events of a change of an offset (`browser_scroll.rs`). At most one is queued.
    Scroll,
    /// `AbortSignal.timeout` (`browser_abort.rs`). The task roots its signal.
    AbortTimeout(E::Obj),
    /// The `error` event of a `Worker` that did not start (`browser_worker.rs`). The task roots its worker.
    Worker(E::Obj),
    /// The `error` event of a `Notification` (`browser_notification.rs`). The task roots its notification.
    Notification(E::Obj),
    /// An event of a `MediaSource` (`browser_mse.rs`). The task roots its object.
    Mse(E::Obj, u8),
    /// The delivery of `IntersectionObserver` entries (`browser_intersection.rs`). At most one is queued.
    Notify,
    /// A face of `document.fonts` moved: the script side settles its promises and fires its events (`browser_fonts.rs`). At most one is queued.
    Fonts,
    /// An idle period (`browser_idle.rs`). At most one is queued.
    Idle,
    /// The timeout of a `requestIdleCallback` callback (`browser_idle.rs`).
    IdleTimeout(u32),
    /// An event or a step of a media element (`browser_media.rs`): the node, the epoch of its load algorithm, the step.
    Media(NodeId, u32, u8),
    /// A step of a CSS transition or animation: its number and the step (`browser_motion.rs`).
    Motion(u64, u8),
    /// The `toggle` event of a `details` (`browser_details.rs`): the node, the old state, the new state (`true` is open). At most one for each node.
    Toggle(NodeId, bool, bool),
}

/// The callback of a timer and its arguments.
struct TimerCall<E: Eng> {
    cb: bare_js_api::Persistent,
    args: Vec<TimerArg<E>>,
}

/// An argument of a timer. A value with no reference into the heap needs no root, so it stays as it is.
enum TimerArg<E: Eng> {
    Plain(E::Raw),
    Held(bare_js_api::Persistent),
}

impl<E: Eng> TimerArg<E> {
    fn new(s: &mut Sc<'_, E>, l: Local<'_>) -> Self {
        let raw = bare_js_api::Engine::raw(s.engine(), l);
        match E::kind(raw) {
            Val::Undefined | Val::Null | Val::Bool(_) | Val::Number(_) | Val::BigInt => TimerArg::Plain(raw),
            _ => TimerArg::Held(s.engine().persist_value(raw)),
        }
    }

    fn value(&self, it: &E::Vm) -> E::Raw {
        match self {
            TimerArg::Plain(v) => *v,
            TimerArg::Held(p) => it.persistent_value(p),
        }
    }
}

struct Timer<E: Eng> {
    call: TimerCall<E>,
    /// `Some(ms)` for `setInterval`.
    interval: Option<u32>,
    nesting: u32,
    /// The queued task, or `None` while the callback of an interval runs.
    key: Option<Key>,
    /// Recurring (see "Settled" below): the delay in ms of an interval, or of a timeout that its own callback armed. 0: a one-shot.
    period: u32,
    /// A recurring timer whose last run was quiet. The settle rule skips it.
    idle: bool,
    /// How long an interval under `RECURRING_MIN_MS` changed nothing (`FAST_QUIET_MS`).
    quiet_ms: u32,
}

struct Port<E: Eng> {
    peer: Option<E::Obj>,
    enabled: bool,
    /// Queued messages.
    inbox: VecDeque<Msg<E>>,
    /// The queued delivery tasks of this port, oldest first: one per message once the port is enabled, else none.
    keys: VecDeque<Key>,
    /// Listener id of the `onmessage` handler.
    handler: Option<u64>,
    /// The port was transferred. The object stays, with no peer and no queue. It cannot be transferred again.
    moved: bool,
    /// Its end in the port hub, once the port crossed to another page or its peer did (`browser_port_hub.rs`).
    me: Option<u64>,
    /// The end of its peer, when the peer is in another page. A port has `peer` or `remote`, never both.
    remote: Option<u64>,
}

/// A queued message: the clone, its byte cost and the new ports of its transfer list (`MessageEvent.ports`).
struct Msg<E: Eng> {
    error: bool,
    data: E::Raw,
    bytes: usize,
    ports: Box<[E::Obj]>,
    /// A message from another page (`browser_child.rs`); `None`: a message of this page.
    from: Option<Box<Sender<E>>>,
}

/// The sender of a message from another page: its origin, and its window in this heap (`None`: no window for it, as for a grandchild).
pub(crate) struct Sender<E: Eng> {
    pub origin: String,
    pub source: Option<E::Obj>,
}

impl<E: Eng> Port<E> {
    fn new(peer: Option<E::Obj>, enabled: bool) -> Port<E> {
        Port { peer, enabled, inbox: VecDeque::new(), keys: VecDeque::new(), handler: None, moved: false, me: None, remote: None }
    }
}

struct MsgEvent<E: Eng> {
    data: E::Raw,
    /// The new ports of the transfer list.
    moved: Box<[E::Obj]>,
    /// The frozen `ports` array, made on the first read.
    ports: Option<E::Raw>,
    /// A message of `window.postMessage` (`browser_basics.rs`): `origin` is the document origin and `source` is the window.
    win: bool,
    /// A message from another page: its `origin` and `source`. Else `win` decides.
    from: Option<Box<Sender<E>>>,
}

#[derive(Clone, Copy)]
struct SProtos<E: Eng> {
    port: E::Obj,
    channel: E::Obj,
    event: E::Obj,
    perf: E::Obj,
}

#[derive(Default)]
pub(crate) struct Sched<E: Eng> {
    limits: SchedLimits,
    /// `Some(t)`: the virtual clock reads `t`. `None`: the monotonic clock.
    virtual_now: Option<f64>,
    /// The last reading of the monotonic clock (ms). The page has seen no time after it.
    last_read: Cell<f64>,
    protos: Option<SProtos<E>>,
    tasks: BTreeMap<Key, Task<E>>,
    seq: u64,
    /// Tasks queued, but not the rendering step or a message: a timer that asks for a frame or posts a message has not queued work (the
    /// frame and the message are judged on their own, `follow_up`).
    work: u64,
    next_timer: u64,
    timers: HashMap<u64, Timer<E>>,
    ports: IdMap<<E as Eng>::Obj, Port<E>>,
    /// Ports taken out of `ports` by a transfer, until `make_ports` gives them a new object. The key is heap-free.
    parked: HashMap<u64, (<E as Eng>::Obj, Port<E>)>,
    next_park: u64,
    /// The ports of this page that have an end in the hub, by end id (in id order, so a take is deterministic).
    ends: BTreeMap<u64, <E as Eng>::Obj>,
    msg_events: IdMap<<E as Eng>::Obj, MsgEvent<E>>,
    queued: usize,
    queued_bytes: usize,
    /// Queued `Task::Select`.
    selects: usize,
    /// Queued `Task::SelectionChange`.
    changes: usize,
    /// Queued `Task::Media`.
    media: usize,
    /// The queued `Task::Toggle` of each `details`.
    pub(crate) toggles: HashMap<NodeId, (Key, bool)>,
    /// Nesting level of the timer task that runs now (0 outside a timer task).
    nesting: u32,
    halted: Option<Fault<E>>,
    /// The callback of the timer task that runs now. A `setTimeout` with the same function is a re-arm.
    running: Option<<E as Eng>::Obj>,
    /// The timer that the running callback armed again.
    rearmed: Option<u64>,
    /// The rendering step runs now (a `requestAnimationFrame` call inside it is a re-registration).
    in_frame: bool,
    /// The last rendering step was quiet and no outside call asked for a frame since.
    frame_idle: bool,
    /// Rendering steps that ran, and the DOM changes of the last one: `None` if it queued work, or an outside call asked for a frame since.
    frames: u64,
    frame_level: Option<u64>,
    /// The last idle period was quiet and no outside request since (`browser_idle.rs`).
    idle_quiet: bool,
    /// An idle callback runs now (a request inside it is the chain asking again).
    pub(crate) in_idle: bool,
}

impl<E: Eng> Sched<E> {
    /// Does the settle rule skip this task? A recurring timer whose last run was quiet, and a rendering step after a quiet one.
    fn skips(&self, t: &Task<E>) -> bool {
        match t {
            Task::Timer(id) => self.timers.get(id).is_some_and(|t| t.idle),
            Task::Render => self.frame_idle,
            Task::Motion(_, step) => *step == crate::browser_motion::ITER_INFINITE,
            Task::Idle | Task::IdleTimeout(_) => self.idle_quiet,
            _ => false,
        }
    }
}

/// What a pump did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pump {
    /// Tasks that ran.
    pub ran: usize,
    /// True when it stopped at `max_tasks` with more work due.
    pub capped: bool,
    /// Due time (ms) of the earliest queued task, if any.
    pub next_due: Option<f64>,
}

/// Counters for tests and the load tool.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SchedStats {
    pub timers: usize,
    pub tasks: usize,
    pub ports: usize,
    pub queued_messages: usize,
    pub queued_message_bytes: usize,
    pub message_events: usize,
    /// The pump ended with a non-throw error and runs no more JS.
    pub halted: bool,
}

/// A task taken out of the queue, ready to run without any borrow.
enum Run<E: Eng> {
    /// `call` is taken from a timeout; an interval keeps it in its `Timer`.
    Timer { id: u64, call: Option<TimerCall<E>>, nesting: u32, repeat: bool },
    Deliver { port: E::Obj, error: bool, data: E::Raw, ports: Box<[E::Obj]>, from: Option<Box<Sender<E>>> },
    Select(NodeId),
    SelectionChange(NodeId),
    DocSelectionChange,
    Render,
    Scroll,
    AbortTimeout(E::Obj),
    Worker(E::Obj),
    Notification(E::Obj),
    Mse(E::Obj, u8),
    Notify,
    Fonts,
    Idle,
    IdleTimeout(u32),
    Media(NodeId, u32, u8),
    Motion(u64, u8),
    Toggle(NodeId, bool, bool),
    Nothing,
}

fn to_int32(n: f64) -> i32 {
    if !n.is_finite() { 0 } else { n.trunc().rem_euclid(4294967296.0) as u32 as i32 }
}

impl<E: Eng> Dom<E> {
    /// `Browser::survive`: the pump stopped on a script budget; let it run again.
    pub(crate) fn clear_budget_halt_sched(&self) {
        let mut s = self.sched.borrow_mut();
        if s.halted.as_ref().is_some_and(crate::browser::is_budget::<E>) {
            s.halted = None;
        }
    }

    /// Does the time move only by hand?
    pub(crate) fn time_is_virtual(&self) -> bool {
        bare_net::vclock::on() || self.sched.borrow().virtual_now.is_some()
    }

    /// Milliseconds since the time origin, on the clock in use.
    pub(crate) fn now_ms(&self) -> f64 {
        if bare_net::vclock::on() {
            return bare_net::vclock::now() - self.vorigin;
        }
        let s = self.sched.borrow();
        match s.virtual_now {
            Some(t) => t,
            None => {
                let t = self.start.elapsed().as_secs_f64() * 1000.0;
                s.last_read.set(t);
                t
            }
        }
    }

    /// The time `t` of this document on the benchmark clock. The first value `g` with `g - vorigin >= t`: a sum and a difference of doubles can
    /// give a value just below `t`, and then a task that is due at `t` would not run at the time that the clock moved to for it.
    pub(crate) fn global(&self, t: f64) -> f64 {
        let mut g = t + self.vorigin;
        while g - self.vorigin < t {
            g = g.next_up();
        }
        g
    }

    /// Virtual clock only: move the clock to `t` ms since the time origin of this document (it never goes back).
    fn move_clock(&self, t: f64) {
        if bare_net::vclock::on() {
            bare_net::vclock::advance_to(self.global(t));
        } else if let Some(c) = &mut self.sched.borrow_mut().virtual_now {
            *c = c.max(t);
        }
    }

    /// The roots of the scheduler: prototypes and the ports with queued tasks. Timers hold persistent handles, which the engine roots.
    pub(crate) fn sched_roots(&self, out: &mut Roots<'_, '_, E>) {
        let s = self.sched.borrow();
        if let Some(p) = s.protos {
            out.extend([p.port, p.channel, p.event, p.perf].map(E::obj_raw));
        }
        // A port with a peer in another page that listens is a root: a message can come at any time.
        out.extend(s.ports.iter().filter(|(_, p)| !p.keys.is_empty() || p.remote.is_some() && p.enabled).map(|(&o, _)| E::obj_raw(o)));
        out.extend(s.tasks.values().filter_map(|t| if let Task::AbortTimeout(o) | Task::Worker(o) | Task::Notification(o) | Task::Mse(o, _) = t { Some(E::obj_raw(*o)) } else { None }));
        // The window is a port too (`queue_window`), but its wrapper has no `Owner::Port`, so `Dom::trace` never reaches
        // `sched_trace_port` for it. Trace its queue here, so a queued `message` keeps its data (a rope, say) through a collection.
        if let Some(&g) = self.global.get()
            && let Some(p) = s.ports.get(&g)
        {
            for m in &p.inbox {
                out.push(m.data);
                out.extend(m.ports.iter().map(|&o| E::obj_raw(o)));
                out.extend(m.from.iter().filter_map(|f| f.source).map(E::obj_raw));
            }
        }
    }

    /// The references of the port `o`: its peer, and the data, ports and senders of its queued messages.
    pub(crate) fn sched_trace_port(&self, o: E::Obj, t: &mut bare_js_api::Tracer<'_, E::Raw>) {
        let s = self.sched.borrow();
        let Some(p) = s.ports.get(&o) else { return };
        let out = &mut Roots::<E>(t);
        out.extend(p.peer.map(E::obj_raw));
        for m in &p.inbox {
            out.push(m.data);
            out.extend(m.ports.iter().map(|&o| E::obj_raw(o)));
            out.extend(m.from.iter().filter_map(|f| f.source).map(E::obj_raw));
        }
    }

    /// The references of the event `o`, if it is a `MessageEvent`: its data, its new ports and its sender.
    pub(crate) fn sched_trace_event(&self, o: E::Obj, t: &mut bare_js_api::Tracer<'_, E::Raw>) {
        let s = self.sched.borrow();
        if s.msg_events.is_empty() {
            return;
        }
        let Some(e) = s.msg_events.get(&o) else { return };
        let out = &mut Roots::<E>(t);
        out.push(e.data);
        out.extend(e.moved.iter().map(|&o| E::obj_raw(o)));
        out.extend(e.ports);
        out.extend(e.from.iter().filter_map(|f| f.source).map(E::obj_raw));
    }

    /// The port `o` is dead: drop its entry and its end. Call `sched_after_ports` once after the dead ports.
    pub(crate) fn sched_forget_port(&self, o: E::Obj) {
        let mut s = self.sched.borrow_mut();
        let Some(p) = s.ports.remove(&o) else { return };
        if let Some(e) = p.me
            && s.ends.get(&e) == Some(&o)
        {
            s.ends.remove(&e);
            if let Some(h) = self.kids.hub() {
                h.remove_end(e);
            }
        }
    }

    /// The `MessageEvent` entry of the dead event `o`.
    pub(crate) fn sched_forget_event(&self, o: E::Obj) {
        let mut s = self.sched.borrow_mut();
        if !s.msg_events.is_empty() {
            s.msg_events.remove(&o);
        }
    }

    /// Ports died: the delivery tasks of dead ports go, and the totals are made again.
    pub(crate) fn sched_after_ports(&self) {
        let mut s = self.sched.borrow_mut();
        let s = &mut *s;
        let ports = &s.ports;
        s.tasks.retain(|_, t| match t {
            Task::Deliver(o) => ports.contains_key(o),
            Task::Timer(_) | Task::Select(_) | Task::SelectionChange(_) | Task::DocSelectionChange | Task::Render | Task::Scroll | Task::AbortTimeout(_) | Task::Worker(_) | Task::Notification(_) | Task::Mse(..) | Task::Notify | Task::Fonts | Task::Idle | Task::IdleTimeout(_) | Task::Media(..) | Task::Motion(..) | Task::Toggle(..) => true,
        });
        s.queued = s.ports.values().map(|p| p.inbox.len()).sum();
        s.queued_bytes = s.ports.values().flat_map(|p| p.inbox.iter().map(|m| m.bytes)).sum();
    }

    // ------------------------------------------------------------ settle

    fn settle_mark(&self) -> Mark {
        let d = self.doc.borrow();
        let queued = self.fetch_queued() + self.scripts_queued() + self.nav.s.borrow().tasks.len();
        Mark { changes: d.revision() + d.text_revision(), queued, seq: self.sched.borrow().work }
    }

    /// Was the run since `mark` quiet? It changed the DOM at most `QUIET_CHANGES` times, queued no fetch, script or
    /// traversal, and queued no task but `own` (the re-arm of itself).
    fn quiet_since(&self, m: Mark, own: u64) -> bool {
        let n = self.settle_mark();
        n.changes - m.changes <= QUIET_CHANGES && n.queued <= m.queued && n.seq - m.seq <= own
    }

    /// Was the frame or the message that a timer set off quiet? A noisy one makes the timers be judged again: the tick that asked for
    /// it was judged without it (`Sched::work`).
    fn follow_up(&self, m: Mark) -> bool {
        let quiet = self.quiet_since(m, 0);
        if !quiet {
            self.sched.borrow_mut().timers.values_mut().for_each(|t| t.idle = false);
        }
        quiet
    }

    /// The driver did work that no run of a timer or a frame saw (it supplied a style sheet): no verdict stands. Each recurring
    /// timer and the frame loop are judged again by their next run.
    pub(crate) fn forget_quiet(&self) {
        let mut s = self.sched.borrow_mut();
        s.frame_idle = false;
        s.frame_level = None;
        s.idle_quiet = false;
        s.timers.values_mut().for_each(|t| t.idle = false);
    }

    /// An idle callback was requested: from outside the idle chain the verdict is taken back.
    pub(crate) fn idle_asked(&self) {
        let mut s = self.sched.borrow_mut();
        if !s.in_idle {
            s.idle_quiet = false;
        }
    }

    // ------------------------------------------------------------ queue

    /// Queue the rendering step at the next frame of the grid (`browser_frame.rs`) unless one is queued.
    pub(crate) fn want_frame(&self) -> R<E, ()> {
        {
            // A frame that someone outside the rendering step asked for was not judged.
            let mut s = self.sched.borrow_mut();
            if !s.in_frame {
                s.frame_idle = false;
                s.frame_level = None;
            }
        }
        if !self.frame.queued.get() {
            let due = self.next_frame();
            self.schedule(due, Task::Render)?;
            self.frame.queued.set(true);
            self.frame.due.set(due);
        } else if self.frame.rest.get() {
            self.frame_soon();
        }
        Ok(())
    }

    /// The next frame of the grid.
    fn next_frame(&self) -> f64 {
        let f = crate::browser_frame::FRAME_MS;
        let now = self.now_ms();
        let due = ((now / f).floor() + 1.0) * f;
        if due - now < 1e-6 { due + f } else { due }
    }

    /// The queued rendering step is due at `due`.
    fn move_frame(&self, due: f64) {
        let mut s = self.sched.borrow_mut();
        let Some(key) = s.tasks.range((self.frame.due.get().to_bits(), 0)..).find(|(_, t)| matches!(t, Task::Render)).map(|(k, _)| *k) else { return };
        let task = s.tasks.remove(&key).expect("listed");
        s.tasks.insert((due.to_bits(), key.1), task);
        self.frame.due.set(due);
    }

    /// The queued rendering step of a page that rested comes at the next frame of the grid.
    pub(crate) fn frame_soon(&self) {
        let due = self.next_frame();
        if self.frame.queued.get() && self.frame.due.get() > due {
            self.move_frame(due);
        }
    }

    /// The page goes to the background: each queued timer moves to the next whole second. It keeps its sequence number, so
    /// timers that share a second run in queue order.
    pub(crate) fn align_timers(&self) {
        let mut s = self.sched.borrow_mut();
        let keys: Vec<Key> = s.tasks.iter().filter(|(k, t)| matches!(t, Task::Timer(_)) && align(f64::from_bits(k.0)) != f64::from_bits(k.0)).map(|(k, _)| *k).collect();
        for k in keys {
            let task = s.tasks.remove(&k).expect("listed");
            let key = (align(f64::from_bits(k.0)).to_bits(), k.1);
            if let Task::Timer(id) = task {
                if let Some(t) = s.timers.get_mut(&id) {
                    t.key = Some(key);
                }
            }
            s.tasks.insert(key, task);
        }
    }

    /// Queue the delivery of `IntersectionObserver` entries now (a task after the current one).
    pub(crate) fn want_notify(&self) -> R<E, ()> {
        self.schedule(self.now_ms(), Task::Notify).map(|_| ())
    }

    pub(crate) fn schedule(&self, due: f64, task: Task<E>) -> R<E, Key> {
        let due = if matches!(task, Task::Timer(_)) && self.basics.background.get() { align(due) } else { due };
        let mut s = self.sched.borrow_mut();
        let seq = s.seq;
        s.seq = seq.checked_add(1).ok_or_else(|| self.lim("task-seq"))?;
        s.work += !matches!(task, Task::Render | Task::Deliver(_) | Task::Idle | Task::IdleTimeout(_)) as u64;
        let key = (due.to_bits(), seq);
        s.tasks.insert(key, task);
        Ok(key)
    }

    /// Check the caps of the tasks that a selection change would queue: `select` (always one per change) and
    /// `selectionchange` (none when this input has one pending). Nothing changes. Call it before any state write.
    pub(crate) fn selection_room(&self, n: NodeId, change: bool, select: bool) -> R<E, ()> {
        let s = self.sched.borrow();
        if select && s.selects >= s.limits.max_select_tasks {
            return Err(self.lim("select-tasks"));
        }
        if change && s.changes >= s.limits.max_selectionchange_tasks && !self.st.borrow().inputs.get(&n).is_some_and(|i| i.sc_pending) {
            return Err(self.lim("selectionchange-tasks"));
        }
        Ok(())
    }

    /// Queue what a selection change needs, after `selection_room` said yes. Selection API "schedule a selectionchange event": nothing
    /// when this input has a task pending; else set the flag and queue. Chrome 155 (`tools/fixtures/ui/chrome-sel.txt`): a change by script
    /// queues `selectionchange` now and `select` for the next frame, where it runs before the callbacks of `requestAnimationFrame` (Chrome
    /// puts the event in the queue of the frame). A change by the user (`user`) queues `select` now, before `selectionchange`.
    pub(crate) fn queue_selection_tasks(&self, n: NodeId, change: bool, select: bool, user: bool) -> R<E, ()> {
        // A key's `select` goes before `selectionchange`; the one of a press or a drag in a text field goes after it (Chrome).
        let after = user && self.st.borrow().ui.sel_drag.is_some();
        if select && user && !after {
            self.schedule(self.now_ms(), Task::Select(n))?;
            self.sched.borrow_mut().selects += 1;
        }
        if change && !self.st.borrow().inputs.get(&n).is_some_and(|i| i.sc_pending) {
            self.schedule(self.now_ms(), Task::SelectionChange(n))?;
            self.sched.borrow_mut().changes += 1;
            self.st.borrow_mut().inputs.entry(n).or_default().sc_pending = true;
        }
        if select && after {
            self.schedule(self.now_ms(), Task::Select(n))?;
            self.sched.borrow_mut().selects += 1;
        }
        if select && !user {
            self.want_frame()?;
            // Just before the frame of the grid, so the task runs before the rendering step even if that was queued earlier.
            self.schedule(self.frame.due.get() - 1e-6, Task::Select(n))?;
            self.sched.borrow_mut().selects += 1;
        }
        Ok(())
    }

    /// Queue a step of the media element `n` (`browser_media.rs`), `delay` ms after the tasks that are due now. Counts against `max_media_tasks`.
    pub(crate) fn queue_media(&self, n: NodeId, epoch: u32, step: u8, delay: f64) -> R<E, ()> {
        {
            let s = self.sched.borrow();
            if s.media >= s.limits.max_media_tasks {
                return Err(self.lim("media-tasks"));
            }
        }
        self.schedule(self.now_ms() + delay, Task::Media(n, epoch, step))?;
        self.sched.borrow_mut().media += 1;
        Ok(())
    }

    /// Queue the abort of a `AbortSignal.timeout` signal in `ms` ms. It counts against `max_timers`.
    pub(crate) fn queue_abort_timeout(&self, o: E::Obj, ms: f64) -> R<E, ()> {
        let n = self.sched.borrow().tasks.values().filter(|t| matches!(t, Task::AbortTimeout(_))).count();
        if n + self.sched.borrow().timers.len() >= self.sched.borrow().limits.max_timers {
            return Err(self.lim("timers"));
        }
        self.schedule(self.now_ms() + ms, Task::AbortTimeout(o)).map(|_| ())
    }

    pub(crate) fn unschedule(&self, key: Key) {
        self.sched.borrow_mut().tasks.remove(&key);
    }

    pub(crate) fn next_due(&self) -> Option<f64> {
        self.sched.borrow().tasks.keys().next().map(|k| f64::from_bits(k.0))
    }

    /// Take the earliest task if it is due at `upto` or before. Gives its due time.
    fn pop_due(&self, upto: f64) -> Option<(f64, Run<E>)> {
        let mut s = self.sched.borrow_mut();
        let s = &mut *s;
        let first = s.tasks.first_entry()?;
        let due = f64::from_bits(first.key().0);
        if due > upto {
            return None;
        }
        let key = *first.key();
        let task = first.remove();
        let run = match task {
            Task::Timer(id) => match s.timers.get_mut(&id) {
                None => Run::Nothing,
                Some(t) => {
                    let (nesting, repeat) = (t.nesting, t.interval.is_some());
                    let call = if repeat {
                        t.key = None;
                        None
                    } else {
                        s.timers.remove(&id).map(|t| t.call)
                    };
                    Run::Timer { id, call, nesting, repeat }
                }
            },
            Task::Select(n) => {
                s.selects -= 1;
                Run::Select(n)
            }
            Task::SelectionChange(n) => {
                s.changes -= 1;
                // "Firing selectionchange event" step 1: the flag is cleared before anything is dispatched.
                if let Some(i) = self.st.borrow_mut().inputs.get_mut(&n) {
                    i.sc_pending = false;
                }
                Run::SelectionChange(n)
            }
            Task::DocSelectionChange => {
                self.range_task_done();
                Run::DocSelectionChange
            }
            Task::Media(n, epoch, step) => {
                s.media -= 1;
                Run::Media(n, epoch, step)
            }
            Task::Render => {
                self.frame.queued.set(false);
                Run::Render
            }
            Task::Scroll => Run::Scroll,
            Task::Motion(id, step) => Run::Motion(id, step),
            Task::Toggle(n, old, new) => {
                s.toggles.remove(&n);
                Run::Toggle(n, old, new)
            }
            Task::Notify => Run::Notify,
            Task::Fonts => Run::Fonts,
            Task::Idle => Run::Idle,
            Task::IdleTimeout(id) => Run::IdleTimeout(id),
            Task::AbortTimeout(o) => Run::AbortTimeout(o),
            Task::Worker(o) => Run::Worker(o),
            Task::Notification(o) => Run::Notification(o),
            Task::Mse(o, ev) => Run::Mse(o, ev),
            Task::Deliver(port) => match s.ports.get_mut(&port) {
                Some(p) if p.keys.front() == Some(&key) => {
                    p.keys.pop_front();
                    match p.inbox.pop_front() {
                        Some(Msg { error, data, bytes, ports, from }) => {
                            s.queued -= 1;
                            s.queued_bytes -= bytes;
                            Run::Deliver { port, error, data, ports, from }
                        }
                        None => Run::Nothing,
                    }
                }
                _ => Run::Nothing,
            },
        };
        Some((due, run))
    }

    /// Run one task: one `host_scope`, then a checkpoint. A throw of the callback is reported.
    fn run_task(&self, it: &mut E::Vm, run: Run<E>) -> R<E, ()> {
        match run {
            Run::Nothing => Ok(()),
            Run::Timer { id, call, nesting, repeat } => {
                let values = |c: &TimerCall<E>| (it.persistent_value(&c.cb), c.args.iter().map(|a| a.value(it)).collect::<Vec<E::Raw>>());
                let (cb, args) = match &call {
                    Some(c) => values(c),
                    None => match self.sched.borrow().timers.get(&id) {
                        Some(t) => values(&t.call),
                        None => return Ok(()),
                    },
                };
                drop(call);
                let mark = self.settle_mark();
                {
                    let mut s = self.sched.borrow_mut();
                    s.nesting = nesting;
                    s.running = if let Val::Object(o) = E::kind(cb) { Some(o) } else { None };
                    s.rearmed = None;
                }
                let this = E::obj_raw(*self.global.get().expect("installed"));
                let r = it.host_scope_o(|it| {
                    it.charge_o(1)?;
                    match it.call_o(cb, this, &args) {
                        Ok(_) => {}
                        Err(Fault::Throw(v)) => self.report(it, v, if repeat { "interval" } else { "timeout" }, Target::Window),
                        Err(e) => return Err(e),
                    }
                    it.host_checkpoint().map(|_| ())
                });
                let rearmed = {
                    let mut s = self.sched.borrow_mut();
                    s.nesting = 0;
                    s.running = None;
                    s.rearmed.take()
                };
                r?;
                let changes = mark.changes;
                let quiet = self.quiet_since(mark, rearmed.is_some() as u64);
                let still = quiet && self.settle_mark().changes == changes;
                let mut s = self.sched.borrow_mut();
                for i in [repeat.then_some(id), rearmed].into_iter().flatten() {
                    if let Some(t) = s.timers.get_mut(&i) {
                        t.idle = match t.interval {
                            Some(ms) if ms < RECURRING_MIN_MS => {
                                t.quiet_ms = if still { (t.quiet_ms + ms).min(FAST_QUIET_MS) } else { t.quiet_ms.saturating_sub(FAST_CHANGE_MS) };
                                t.quiet_ms >= FAST_QUIET_MS && ms >= FAST_MIN_MS
                            }
                            _ => t.period > 0 && quiet,
                        };
                    }
                }
                drop(s);
                if repeat {
                    self.requeue_interval(id, nesting + 1)?;
                }
                Ok(())
            }
            Run::Select(n) | Run::SelectionChange(n) => it.host_scope_o(|it| {
                it.charge_o(1)?;
                self.fire_at_input(it, n, if matches!(run, Run::Select(_)) { "select" } else { "selectionchange" })?;
                it.host_checkpoint().map(|_| ())
            }),
            Run::DocSelectionChange => it.host_scope_o(|it| {
                it.charge_o(1)?;
                self.fire_at_document(it, "selectionchange")?;
                it.host_checkpoint().map(|_| ())
            }),
            Run::Toggle(n, old, new) => it.host_scope_o(|it| {
                it.charge_o(1)?;
                self.toggle_task(it, n, old, new)?;
                it.host_checkpoint().map(|_| ())
            }),
            Run::Media(n, epoch, step) => it.host_scope_o(|it| {
                it.charge_o(1)?;
                self.media_task(it, n, epoch, step)?;
                it.host_checkpoint().map(|_| ())
            }),
            Run::Render => {
                let mark = self.settle_mark();
                self.sched.borrow_mut().in_frame = true;
                let r = it.host_scope_o(|it| {
                    it.charge_o(1)?;
                    self.frame_run(it)
                });
                self.sched.borrow_mut().in_frame = false;
                r?;
                // The step queues the next one itself while callbacks wait. That is not counted as work (see `Sched::work`).
                let quiet = self.follow_up(mark);
                let n = self.settle_mark();
                let mut s = self.sched.borrow_mut();
                s.frame_idle = quiet;
                s.frames += 1;
                s.frame_level = (n.queued <= mark.queued && n.seq == mark.seq).then(|| n.changes - mark.changes);
                let loops = s.frame_level.is_some();
                drop(s);
                if loops && self.frame.rest.get() && self.frame.queued.get() {
                    self.move_frame(self.frame.due.get() + crate::browser_frame::REST_MS - crate::browser_frame::FRAME_MS);
                }
                Ok(())
            }
            Run::Motion(id, step) => {
                it.host_scope_o(|it| {
                    it.charge_o(1)?;
                    self.motion_task(it, id, step)?;
                    it.host_checkpoint().map(|_| ())
                })
            }
            Run::Idle | Run::IdleTimeout(_) => {
                let mark = self.settle_mark();
                self.sched.borrow_mut().in_idle = true;
                let r = it.host_scope_o(|it| {
                    it.charge_o(1)?;
                    match run {
                        Run::IdleTimeout(id) => self.idle_timeout(it, id),
                        _ => self.idle_run(it),
                    }
                });
                self.sched.borrow_mut().in_idle = false;
                // A period that only moved behind a task or the frame ran nothing and has no verdict.
                if r? {
                    let quiet = self.follow_up(mark);
                    self.sched.borrow_mut().idle_quiet = quiet;
                }
                Ok(())
            }
            Run::Notify => it.host_scope_o(|it| {
                it.charge_o(1)?;
                self.io_notify(it)
            }),
            Run::Fonts => it.host_scope_o(|it| {
                it.charge_o(1)?;
                self.fonts_task(it)
            }),
            Run::Scroll => it.host_scope_o(|it| {
                it.charge_o(1)?;
                self.flush_scroll(it)?;
                it.host_checkpoint().map(|_| ())
            }),
            Run::AbortTimeout(o) => it.host_scope_o(|it| {
                it.charge_o(1)?;
                self.abort_timeout_fired(it, o)?;
                it.host_checkpoint().map(|_| ())
            }),
            Run::Worker(o) => it.host_scope_o(|it| {
                it.charge_o(1)?;
                self.worker_failed(it, o)?;
                it.host_checkpoint().map(|_| ())
            }),
            Run::Notification(o) => it.host_scope_o(|it| {
                it.charge_o(1)?;
                self.notification_failed(it, o)?;
                it.host_checkpoint().map(|_| ())
            }),
            Run::Mse(o, ev) => it.host_scope_o(|it| {
                it.charge_o(1)?;
                self.mse_fire(it, o, ev)?;
                it.host_checkpoint().map(|_| ())
            }),
            Run::Deliver { port, error, data, ports, from } => {
                let mark = self.settle_mark();
                it.host_scope_o(|it| {
                    it.charge_o(1)?;
                    let win = self.global.get() == Some(&port);
                    let target = if win { Target::Window } else { Target::Obj(port) };
                    let ty = if error { "messageerror" } else { "message" };
                    if self.st.borrow().listeners.get(&target).is_some_and(|v| v.iter().any(|l| &*l.ty == ty)) {
                        let ev = self.new_msg_event(it, ty, data, win, ports, from)?;
                        // The user agent fires it: `isTrusted` is true, as in a browser.
                        self.st.borrow_mut().events.get_mut(&ev).expect("just made").trusted = true;
                        self.dispatch(it, target, ev)?;
                    }
                    it.host_checkpoint().map(|_| ())
                })?;
                self.follow_up(mark);
                Ok(())
            }
        }
    }

    fn requeue_interval(&self, id: u64, nesting: u32) -> R<E, ()> {
        let now = self.now_ms();
        let Some((interval, level)) = self.sched.borrow().timers.get(&id).map(|t| (t.interval.unwrap_or(0), nesting.min(1 << 20))) else { return Ok(()) };
        let delay = if level > 5 { interval.max(4) } else { interval };
        let key = self.schedule(now + delay as f64, Task::Timer(id))?;
        let mut s = self.sched.borrow_mut();
        if let Some(t) = s.timers.get_mut(&id) {
            t.key = Some(key);
            t.nesting = level;
        }
        Ok(())
    }

    // ------------------------------------------------------------ install

    pub(crate) fn install_scheduler<'s>(&self, s: &mut Sc<'s, E>) -> Res<'s, ()> {
        let g = s.global();
        let p = self.p();
        let (port, channel, event, perf) = (self.obj_s(s, p.et)?, self.plain_s(s)?, self.obj_s(s, p.event)?, self.plain_s(s)?);
        self.sched.borrow_mut().protos = Some(SProtos { port, channel, event, perf });
        for (name, h, len) in [
            ("setTimeout", set_timeout as HS<E>, 1),
            ("setInterval", set_interval as HS<E>, 1),
            ("clearTimeout", clear_timer as HS<E>, 1),
            ("clearInterval", clear_timer as HS<E>, 1),
            ("queueMicrotask", queue_microtask as HS<E>, 1),
        ] {
            let f = self.add_fn_s(s, h, name, len, HostFn::Method)?;
            s.define_str(g, name, f, Attrs::ALL)?;
        }
        // interface objects. The tag makes `Object.prototype.toString` give `[object MessagePort]`: code that finds the ports of a
        // message by their tag puts them in the transfer list.
        for (name, proto, ctor) in [
            ("MessageChannel", channel, Some(message_channel_ctor as HS<E>)),
            ("MessagePort", port, None),
        ] {
            self.interface_s(s, proto, name, ctor.unwrap_or(illegal), 0, if ctor.is_some() { HostFn::Ctor } else { HostFn::Method })?;
            self.tag_s(s, proto, name)?;
        }
        self.interface_s(s, event, "MessageEvent", illegal, 0, HostFn::Method)?;
        let po = self.obj_local(s, port);
        table!(rows1 = [
            Row::method(1, "postMessage", 1, port_post_message).enumerable(),
            Row::method(1, "start", 0, port_start).enumerable(),
            Row::method(1, "close", 0, port_close).enumerable(),
            Row::get(2, "onmessage", port_onmessage, Some(set_port_onmessage)),
        ]);
        let targets = [po, self.obj_local(s, port)];
        self.install_rows(s, &targets, &rows1::T::<E>::V)?;
        for (name, h) in [("data", msg_data as HS<E>), ("origin", msg_origin), ("lastEventId", msg_empty), ("source", msg_source), ("ports", msg_ports)] {
            self.def_get_at(s, event, name, h, None)?;
        }
        let pl = self.obj_local(s, perf);
        self.def_method_l(s, pl, "now", 0, performance_now, true)?;
        crate::browser_perf::install(self, s, perf)?;
        let po = self.obj_with_s(s, perf)?;
        s.define_str(g, "performance", po, Attrs::ALL)?;
        Ok(())
    }

    // ------------------------------------------------------------ messages

    /// Queue a `message` event for the window: one delivery task. The window is a port of the table with no peer. `data` is already cloned.
    pub(crate) fn post_window(&self, data: E::Raw, ports: Box<[E::Obj]>) -> R<E, ()> {
        self.queue_window(data, ports, crate::browser_basics::MESSAGE_COST, None)
    }

    /// The most messages that a page queues (also the bound of the outbox for other pages).
    pub(crate) fn max_messages(&self) -> usize {
        self.sched.borrow().limits.max_queued_messages
    }

    /// The most bytes that the queued messages of a page hold (also the bound of the port hub).
    pub(crate) fn sched_max_message_bytes(&self) -> usize {
        self.sched.borrow().limits.max_queued_message_bytes
    }

    /// `post_window` with the byte cost, and the sender when the message comes from another page.
    pub(crate) fn queue_window(&self, data: E::Raw, ports: Box<[E::Obj]>, cost: usize, from: Option<Box<Sender<E>>>) -> R<E, ()> {
        let g = *self.global.get().expect("installed");
        self.queue_port(g, data, ports, cost, from)
    }

    /// Queue a message at the port `g`, which has no peer: the window or a `BroadcastChannel` (`browser_broadcast.rs`).
    pub(crate) fn queue_port(&self, g: E::Obj, data: E::Raw, ports: Box<[E::Obj]>, cost: usize, from: Option<Box<Sender<E>>>) -> R<E, ()> {
        self.queue_delivered(g, data, ports, cost, from, false)
    }

    pub(crate) fn queue_delivered(&self, g: E::Obj, data: E::Raw, ports: Box<[E::Obj]>, cost: usize, from: Option<Box<Sender<E>>>, error: bool) -> R<E, ()> {
        {
            let s = self.sched.borrow();
            if s.queued >= s.limits.max_queued_messages {
                return Err(self.lim("messages"));
            }
            if s.queued_bytes.saturating_add(cost) > s.limits.max_queued_message_bytes {
                return Err(self.lim("message-bytes"));
            }
        }
        let key = self.schedule(self.now_ms(), Task::Deliver(g))?;
        let mut s = self.sched.borrow_mut();
        s.queued += 1;
        s.queued_bytes += cost;
        let p = s.ports.entry(g).or_insert(Port::new(None, true));
        p.inbox.push_back(Msg { error, data, bytes: cost, ports, from });
        p.keys.push_back(key);
        Ok(())
    }

    fn new_msg_event(&self, it: &mut E::Vm, ty: &str, data: E::Raw, win: bool, moved: Box<[E::Obj]>, from: Option<Box<Sender<E>>>) -> R<E, E::Obj> {
        let proto = self.sched.borrow().protos.expect("installed").event;
        let e = self.new_event_proto(it, ty, false, false, false, proto)?;
        self.sched.borrow_mut().msg_events.insert(e, MsgEvent { data, moved, ports: None, win, from });
        Ok(e)
    }

    fn port_of<'s>(&self, s: &mut Sc<'s, E>, this: Local<'s>) -> Res<'s, E::Obj> {
        match obj_id::<E>(s, this).filter(|o| self.sched.borrow().ports.contains_key(o)) {
            Some(o) => Ok(o),
            None => Err(s.type_error("Illegal invocation")),
        }
    }

    /// Queue a delivery task for each message of `port` that has none, if the port is enabled.
    fn start_port(&self, port: E::Obj) -> R<E, ()> {
        let now = self.now_ms();
        let missing = {
            let s = self.sched.borrow();
            match s.ports.get(&port) {
                Some(p) if !p.enabled => p.inbox.len(),
                _ => 0,
            }
        };
        if let Some(p) = self.sched.borrow_mut().ports.get_mut(&port) {
            p.enabled = true;
        }
        for _ in 0..missing {
            let key = self.schedule(now, Task::Deliver(port))?;
            if let Some(p) = self.sched.borrow_mut().ports.get_mut(&port) {
                p.keys.push_back(key);
            }
        }
        Ok(())
    }

    /// The message, its byte cost and the new ports of its transfer list, or the error that `postMessage` throws.
    /// No list: a scalar needs no snapshot.
    pub(crate) fn clone_payload<'s>(&self, s: &mut Sc<'s, E>, v: Local<'s>, list: &[E::Obj]) -> Res<'s, (Local<'s>, usize, Box<[E::Obj]>)> {
        if !list.is_empty() {
            let (data, ports, bytes) = crate::browser_navigation_state::clone_with(self, s, v, list)?;
            return Ok((data, 16usize.saturating_add(bytes), ports.into_boxed_slice()));
        }
        let none = Box::default();
        match s.type_of(v) {
            Type::Undefined | Type::Null | Type::Boolean | Type::Number => Ok((v, 16, none)),
            Type::String => {
                let len = s.as_str(v).map_or(0, |t| t.len());
                s.charge((len / 64) as u64)?;
                Ok((v, 16usize.saturating_add(len.saturating_mul(2)), none))
            }
            Type::Symbol => Err(self.dom_err_s(s, "DataCloneError", "Symbol could not be cloned.")),
            Type::BigInt => Ok((v, 16usize.saturating_add(s.bigint_limbs(v).saturating_mul(8)), none)),
            Type::Function => Err(self.dom_err_s(s, "DataCloneError", "function could not be cloned.")),
            Type::Object if s.is_callable(v) => Err(self.dom_err_s(s, "DataCloneError", "function could not be cloned.")),
            Type::Object => {
                let (data, _, bytes) = crate::browser_navigation_state::clone_with(self, s, v, &[])?;
                Ok((data, 16usize.saturating_add(bytes), none))
            }
        }
    }

    /// The transfer argument of `MessagePort.postMessage`: a sequence, or a `{ transfer }` dictionary.
    pub(crate) fn transfer_arg<'s>(&self, s: &mut Sc<'s, E>, v: Local<'s>, own: Option<E::Obj>) -> Res<'s, Vec<E::Obj>> {
        const CTX: &str = "Failed to execute 'postMessage' on 'MessagePort'";
        match s.type_of(v) {
            Type::Undefined | Type::Null => Ok(Vec::new()),
            Type::Object | Type::Function => match s.iter_open(v)? {
                Some(iter) => self.transfer_items(s, iter, own),
                None => {
                    let t = s.get_str(v, "transfer")?;
                    self.transfer_list(s, t, own, CTX)
                }
            },
            _ => Err(s.type_error(&format!("{CTX}: The transfer argument is not an object."))),
        }
    }

    /// The items of a transfer list (HTML "StructuredSerializeWithTransfer", step 1). `v` is `undefined`, `null` or an iterable
    /// of objects. Each item is a `MessagePort` or an `ArrayBuffer`, once, and not detached or transferred before; `own` (the port
    /// of `postMessage`) is not allowed. Anything else throws `DataCloneError`. Nothing changes.
    pub(crate) fn transfer_list<'s>(&self, s: &mut Sc<'s, E>, v: Local<'s>, own: Option<E::Obj>, ctx: &str) -> Res<'s, Vec<E::Obj>> {
        if is_nullish::<E>(s, v) {
            return Ok(Vec::new());
        }
        let Some(iter) = s.iter_open(v)? else {
            return Err(s.type_error(&format!("{ctx}: The provided value cannot be converted to a sequence.")));
        };
        self.transfer_items(s, iter, own)
    }

    fn transfer_items<'s>(&self, s: &mut Sc<'s, E>, mut iter: Iter<'s>, own: Option<E::Obj>) -> Res<'s, Vec<E::Obj>> {
        let mut list: Vec<E::Obj> = Vec::new();
        // The locals of an item are dropped after each step: a long list does not grow the handle stack.
        let base = s.engine().stack_len();
        while let Some(v) = s.iter_next(&mut iter)? {
            let bad = |d: &Dom<E>, s: &mut Sc<'s, E>, why: &str| d.dom_err_s(s, "DataCloneError", why);
            let Some(o) = obj_id::<E>(s, v) else { return Err(bad(self, s, "Value not transferable.")) };
            // A buffer has bytes (empty when detached) and no view; a typed array and a `DataView` have both.
            let buffer = s.bytes(v).is_some() && s.view(v).is_none();
            if !buffer && !self.sched.borrow().ports.contains_key(&o) || self.global.get() == Some(&o) {
                return Err(bad(self, s, "Value not transferable."));
            }
            if Some(o) == own {
                return Err(bad(self, s, "Transfer list contains source port."));
            }
            if buffer && s.is_detached(v) || !buffer && !self.port_movable(o) {
                return Err(bad(self, s, "Transfer list contains a detached item."));
            }
            if list.contains(&o) {
                return Err(bad(self, s, "Transfer list contains duplicate entries."));
            }
            list.push(o);
            s.engine().stack_truncate(base);
        }
        Ok(list)
    }

    /// Is `o` a port that no transfer has moved?
    pub(crate) fn port_movable(&self, o: E::Obj) -> bool {
        self.global.get() != Some(&o) && self.sched.borrow().ports.get(&o).is_some_and(|p| !p.moved)
    }

    /// Take the port `o` out of the port table for a transfer. The object stays as a neutered shell. Its queued delivery tasks are
    /// dropped (the new port starts disabled, as in the Standard, and `start_port` queues them again). Returns the key for `make_ports`.
    pub(crate) fn park_port(&self, o: E::Obj) -> u64 {
        let mut s = self.sched.borrow_mut();
        let s = &mut *s;
        let mut shell = Port::new(None, false);
        shell.moved = true;
        let mut rec = std::mem::replace(s.ports.get_mut(&o).expect("checked"), shell);
        for k in rec.keys.drain(..) {
            s.tasks.remove(&k);
        }
        rec.enabled = false;
        rec.handler = None;
        s.next_park += 1;
        let key = s.next_park;
        s.parked.insert(key, (o, rec));
        key
    }

    /// New port objects for parked records, in the order of `keys`. Each takes the peer link, the queue and the byte cost of its
    /// record. The peer, if it is not in `keys` too, points to the new object.
    pub(crate) fn make_ports<'s>(&self, s: &mut Sc<'s, E>, keys: &[u64]) -> Res<'s, Vec<E::Obj>> {
        if keys.is_empty() {
            return Ok(Vec::new());
        }
        if self.sched.borrow().ports.len() + keys.len() > self.sched.borrow().limits.max_ports {
            return Err(self.lim_s(s, "message-ports"));
        }
        let proto = self.sched.borrow().protos.expect("installed").port;
        let mut news = Vec::with_capacity(keys.len());
        for _ in keys {
            news.push(self.obj_s(s, proto)?);
        }
        let mut st = self.st.borrow_mut();
        let mut sc = self.sched.borrow_mut();
        let olds: Vec<E::Obj> = keys.iter().map(|k| sc.parked[k].0).collect();
        for (k, &new) in keys.iter().zip(&news) {
            let (old, mut rec) = sc.parked.remove(k).expect("parked");
            if let Some(q) = rec.peer {
                match olds.iter().position(|&o| o == q) {
                    Some(i) => rec.peer = Some(news[i]),
                    None => {
                        if let Some(r) = sc.ports.get_mut(&q).filter(|r| r.peer == Some(old)) {
                            r.peer = Some(new);
                        }
                    }
                }
            }
            st.add_target(s.engine(), new, Owner::Port(new));
            if let Some(e) = rec.me {
                sc.ends.insert(e, new);
            }
            sc.ports.insert(new, rec);
        }
        Ok(news)
    }
}

fn illegal<'s, E: Eng>(_: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    Err(s.type_error("Illegal constructor"))
}

// ------------------------------------------------------------------------------------------ timers

fn set_timer<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>, repeat: bool) -> Res<'s, Local<'s>> {
    crate::browser_frame::window_this(d, s, this)?;
    let name = if repeat { "setInterval" } else { "setTimeout" };
    let Some(cb) = a.get(0) else {
        return Err(s.type_error(&format!("Failed to execute '{name}' on 'Window': 1 argument required, but only 0 present.")));
    };
    // A handler that is not a function is converted to a string and runs as global code (the realm's `eval`), without the extra arguments.
    let raw = bare_js_api::Engine::raw(s.engine(), cb);
    let src = if s.engine().is_callable_value(raw) { None } else { Some(s.to_string(cb)?) };
    let cb = if src.is_some() { s.eval_function()? } else { cb };
    let cbv = bare_js_api::Engine::raw(s.engine(), cb);
    let n = match a.get(1) {
        Some(dl) => match E::kind(bare_js_api::Engine::raw(s.engine(), dl)) {
            Val::Number(n) => n,
            _ => s.to_number(dl)?,
        },
        None => f64::NAN,
    };
    let mut delay = to_int32(n).max(0) as u32;
    let argc = if src.is_some() { 1 } else { a.len().saturating_sub(2) };
    let now = d.now_ms();
    let (id, level) = {
        let sc = d.sched.borrow();
        if argc > sc.limits.max_timer_args {
            return Err(d.lim_s(s, "timer-args"));
        }
        if sc.timers.len() >= sc.limits.max_timers {
            return Err(d.lim_s(s, "timers"));
        }
        let id = sc.next_timer + 1;
        if id > i32::MAX as u64 {
            return Err(d.lim_s(s, "timer-ids"));
        }
        (id, sc.nesting.saturating_add(1))
    };
    if level > 5 && delay < 4 {
        delay = 4;
    }
    s.charge(1 + argc as u64)?;
    let args = match src {
        Some(src) => vec![TimerArg::new(s, src)],
        None if argc == 0 => Vec::new(),
        None => (2..a.len()).map(|i| TimerArg::new(s, a.get(i).expect("in range"))).collect(),
    };
    let call = TimerCall { cb: s.engine().persist_value(cbv), args };
    let key = lift::<E, _>(s, d.schedule(now + delay as f64, Task::Timer(id)))?;
    let cb_obj = if let Val::Object(o) = E::kind(cbv) { Some(o) } else { None };
    let mut sc = d.sched.borrow_mut();
    sc.next_timer = id;
    let rearm = cb_obj.is_some_and(|o| sc.running == Some(o));
    let period = if delay >= RECURRING_MIN_MS && (repeat || rearm) { delay } else { 0 };
    if rearm && period > 0 {
        sc.rearmed = Some(id);
    }
    sc.timers.insert(id, Timer { call, interval: repeat.then_some(delay), nesting: level, key: Some(key), period, idle: false, quiet_ms: 0 });
    Ok(s.number(id as f64))
}

/// The due time of a timer of a hidden page: the next whole second of the clock, as Chrome aligns the wake-ups of a background tab.
fn align(due: f64) -> f64 {
    (due / 1000.0).ceil() * 1000.0
}

/// Call `cb(arg)` in a new task, as a timer of delay 0 that no script can clear (the callback of `canvas.toBlob`).
pub(crate) fn queue_call<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, cb: Local<'s>, arg: Local<'s>) -> Res<'s, ()> {
    let id = {
        let sc = d.sched.borrow();
        if sc.timers.len() >= sc.limits.max_timers {
            return Err(d.lim_s(s, "timers"));
        }
        sc.next_timer + 1
    };
    let call = TimerCall { cb: s.persist(cb), args: vec![TimerArg::new(s, arg)] };
    let key = lift::<E, _>(s, d.schedule(d.now_ms(), Task::Timer(id)))?;
    let mut sc = d.sched.borrow_mut();
    sc.next_timer = id;
    sc.timers.insert(id, Timer { call, interval: None, nesting: 1, key: Some(key), period: 0, idle: false, quiet_ms: 0 });
    Ok(())
}

fn set_timeout<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    set_timer(d, s, this, a, false)
}

fn set_interval<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    set_timer(d, s, this, a, true)
}

fn clear_timer<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    crate::browser_frame::window_this(d, s, this)?;
    let v = arg_s::<E>(s, a, 0);
    let n = s.to_number(v)?;
    let id = to_int32(n);
    let mut sc = d.sched.borrow_mut();
    if id > 0
        && let Some(t) = sc.timers.remove(&(id as u64))
        && let Some(k) = t.key
    {
        sc.tasks.remove(&k);
    }
    Ok(s.undefined())
}

fn queue_microtask<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    crate::browser_frame::window_this(d, s, this)?;
    let cb = raw_arg::<E>(s, a, 0).unwrap_or(E::undef());
    if !s.engine().is_callable_value(cb) {
        return Err(s.type_error("Failed to execute 'queueMicrotask' on 'Window': parameter 1 is not of type 'Function'."));
    }
    let r = s.engine().queue_microtask_o(cb);
    lift::<E, _>(s, r)?;
    Ok(s.undefined())
}

fn performance_now<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    // On the virtual clock a read takes a little time, so that a loop that waits for `performance.now()` to pass a value ends.
    if bare_net::vclock::on() {
        bare_net::vclock::advance_by(bare_net::vclock::READ_MS);
    }
    Ok(s.number(d.now_ms()))
}

// ------------------------------------------------------------------------------------------ message ports

fn message_channel_ctor<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    if d.sched.borrow().ports.len() + 2 > d.sched.borrow().limits.max_ports {
        return Err(d.lim_s(s, "message-ports"));
    }
    let protos = d.sched.borrow().protos.expect("installed");
    let p1 = d.obj_s(s, protos.port)?;
    let l1 = d.obj_local(s, p1);
    let p2 = d.obj_s(s, protos.port)?;
    let l2 = d.obj_local(s, p2);
    let ch = d.obj_s(s, protos.channel)?;
    let lc = d.obj_local(s, ch);
    let fixed = Attrs { writable: false, enumerable: false, configurable: false };
    s.define_str(lc, "port1", l1, fixed)?;
    s.define_str(lc, "port2", l2, fixed)?;
    let mut st = d.st.borrow_mut();
    let mut sc = d.sched.borrow_mut();
    for (me, peer) in [(p1, p2), (p2, p1)] {
        st.add_target(s.engine(), me, Owner::Port(me));
        sc.ports.insert(me, Port::new(Some(peer), false));
    }
    Ok(lc)
}

impl<E: Eng> Dom<E> {
    /// The ports of a record `c` (made by `clone_state_with`, so still `Transfer::Port`) leave for another page: each becomes a
    /// `Transfer::End`. A port with a peer in this page makes the peer a port with an end here: the pair is split. A port that crossed
    /// before keeps its ends. The messages that wait in the port move with it, as wires, in order. A waiting message that carries ports
    /// is dropped, with one warning (a known limit).
    pub(crate) fn export_ports<'s>(&self, s: &mut Sc<'s, E>, c: &mut bare_js_api::Cloned) -> Res<'s, ()> {
        let xf = c.moved_mut();
        let port_key = |m: &bare_js_api::Moved| match m {
            bare_js_api::Moved::Host(b) => match b.downcast_ref::<Transfer>() {
                Some(Transfer::Port(k)) => Some(*k),
                _ => None,
            },
            bare_js_api::Moved::Buffer(_) | bare_js_api::Moved::Data(_) => None,
        };
        if !xf.iter().any(|m| port_key(m).is_some()) {
            return Ok(());
        }
        let Some(hub) = self.kids.hub() else {
            return Err(self.dom_err_s(s, "DataCloneError", "A MessagePort could not move to another page."));
        };
        let page = self.kids.page.get();
        let mut recs: Vec<(usize, E::Obj, Port<E>)> = Vec::new();
        {
            let mut s = self.sched.borrow_mut();
            for (i, t) in xf.iter().enumerate() {
                if let Some(k) = port_key(t) {
                    let (o, rec) = s.parked.remove(&k).expect("parked");
                    s.queued -= rec.inbox.len();
                    s.queued_bytes -= rec.inbox.iter().map(|m| m.bytes).sum::<usize>();
                    recs.push((i, o, rec));
                }
            }
        }
        let mut warned = false;
        let mut waiting: Vec<Vec<Wire>> = Vec::with_capacity(recs.len());
        for (_, _, rec) in &mut recs {
            let mut ws = Vec::with_capacity(rec.inbox.len());
            for m in std::mem::take(&mut rec.inbox) {
                if !m.ports.is_empty() {
                    if !std::mem::replace(&mut warned, true) {
                        crate::browser_console::push_text(self, s.engine(), crate::browser_console::ConsoleLevel::Warn, "A message that waited in a MessagePort and carried ports was dropped when the port moved to another page");
                    }
                    continue;
                }
                let base = s.engine().stack_len();
                let data = s.engine().raw_local(&m.data);
                let cloned = crate::browser_navigation_state::clone_state_with(self, s, data, &[])?;
                s.engine().stack_truncate(base);
                ws.push(Wire { cloned, bytes: m.bytes, origin: None, error: m.error });
            }
            waiting.push(ws);
        }
        let olds: Vec<E::Obj> = recs.iter().map(|r| r.1).collect();
        let ids: Vec<u64> = recs.iter().map(|r| r.2.me.unwrap_or_else(|| hub.new_end(None))).collect();
        for (j, (i, _, rec)) in recs.iter().enumerate() {
            let me = ids[j];
            let remote = match (rec.me, rec.peer) {
                (Some(_), _) => rec.remote,
                (None, Some(q)) => match olds.iter().position(|&o| o == q) {
                    // Both ends of the pair are in the list.
                    Some(k) => Some(ids[k]),
                    // The peer stays here: it gets an end of this page.
                    None => {
                        let mut s = self.sched.borrow_mut();
                        let s = &mut *s;
                        s.ports.get_mut(&q).map(|qp| {
                            let eq = hub.new_end(Some(page));
                            (qp.peer, qp.remote, qp.me) = (None, Some(me), Some(eq));
                            s.ends.insert(eq, q);
                            eq
                        })
                    }
                },
                (None, None) => None,
            };
            hub.set_owner(me, None);
            hub.prepend(me, std::mem::take(&mut waiting[j]));
            self.sched.borrow_mut().ends.remove(&me);
            xf[*i] = bare_js_api::Moved::Host(Box::new(Transfer::End { me, remote }));
        }
        Ok(())
    }

    /// New port objects for the ends of a message that came from another page, in the order of `ends`. Each port starts disabled and
    /// takes the wires that wait for its end. The page owns the ends from now on.
    pub(crate) fn import_ends<'s>(&self, s: &mut Sc<'s, E>, ends: &[(u64, Option<u64>)]) -> Res<'s, Vec<E::Obj>> {
        let Some(hub) = self.kids.hub() else {
            return Err(self.dom_err_s(s, "DataCloneError", "A MessagePort could not move to this page."));
        };
        if self.sched.borrow().ports.len() + ends.len() > self.sched.borrow().limits.max_ports {
            return Err(self.lim_s(s, "message-ports"));
        }
        let proto = self.sched.borrow().protos.expect("installed").port;
        let mut news = Vec::with_capacity(ends.len());
        for _ in ends {
            news.push(self.obj_s(s, proto)?);
        }
        let page = self.kids.page.get();
        {
            let it = s.engine();
            let mut st = self.st.borrow_mut();
            let mut s = self.sched.borrow_mut();
            for (&(me, remote), &new) in ends.iter().zip(&news) {
                let mut p = Port::new(None, false);
                // An end that was removed while the port was in flight (its message was dropped, or its page ended) leaves a closed port.
                if hub.has(me) {
                    (p.me, p.remote) = (Some(me), remote);
                    hub.set_owner(me, Some(page));
                    s.ends.insert(me, new);
                }
                st.add_target(it, new, Owner::Port(new));
                s.ports.insert(new, p);
            }
        }
        for (&(me, _), &new) in ends.iter().zip(&news) {
            if self.sched.borrow().ends.get(&me) == Some(&new) {
                self.take_end(s, &hub, me, new)?;
            }
        }
        Ok(news)
    }

    /// Move the wires that wait for the ends of this page into their ports (the driver calls it when the hub is busy). Returns the count.
    pub(crate) fn take_wires<'s>(&self, s: &mut Sc<'s, E>) -> Res<'s, usize> {
        let Some(hub) = self.kids.hub() else { return Ok(0) };
        let ends: Vec<(u64, E::Obj)> = self.sched.borrow().ends.iter().map(|(&e, &o)| (e, o)).collect();
        let mut n = 0;
        for (e, o) in ends {
            n += self.take_end(s, &hub, e, o)?;
        }
        Ok(n)
    }

    /// The wires of `end` become messages of its port `obj`, in order. A message over the bounds of this page is dropped, with a warning.
    fn take_end<'s>(&self, s: &mut Sc<'s, E>, hub: &crate::browser_port_hub::PortHub, end: u64, obj: E::Obj) -> Res<'s, usize> {
        let mut n = 0;
        while let Some(mut w) = hub.pop(end) {
            n += 1;
            let full = {
                let s = self.sched.borrow();
                s.queued >= s.limits.max_queued_messages || s.queued_bytes.saturating_add(w.bytes) > s.limits.max_queued_message_bytes
            };
            if full {
                hub.release(w.cloned.moved());
                crate::browser_console::push_text(self, s.engine(), crate::browser_console::ConsoleLevel::Warn, "A message for a MessagePort was dropped: the queue of its page is full");
                continue;
            }
            let bytes = w.bytes;
            let base = s.engine().stack_len();
            let (data, ports, failed) = self.receive_clone(s, &mut w.cloned)?;
            let error = failed || w.error;
            s.engine().stack_truncate(base);
            let enabled = self.sched.borrow().ports.get(&obj).is_some_and(|p| p.enabled);
            let key = if enabled { Some(lift::<E, _>(s, self.schedule(self.now_ms(), Task::Deliver(obj)))?) } else { None };
            let mut s = self.sched.borrow_mut();
            s.queued += 1;
            s.queued_bytes += bytes;
            if let Some(p) = s.ports.get_mut(&obj) {
                let from = w.origin.take().map(|o| Box::new(Sender { origin: o.to_string(), source: None }));
                p.inbox.push_back(Msg { error, data, bytes, ports: ports.into_boxed_slice(), from });
                p.keys.extend(key);
            }
        }
        Ok(n)
    }

    /// A `MessagePort` with no peer (the `port` of a `SharedWorker` that did not start): it takes messages and delivers none.
    pub(crate) fn new_port(&self, it: &mut E::Vm) -> R<E, E::Obj> {
        if self.sched.borrow().ports.len() + 1 > self.sched.borrow().limits.max_ports {
            return Err(self.lim("message-ports"));
        }
        let protos = self.sched.borrow().protos.expect("installed");
        let p = self.obj(it, protos.port)?;
        self.st.borrow_mut().add_target(it, p, Owner::Port(p));
        self.sched.borrow_mut().ports.insert(p, Port::new(None, false));
        Ok(p)
    }

    /// Make `o` an enabled port with no peer: a `BroadcastChannel` takes its messages through the port queue. With a port hub, the
    /// channel also gets an end there, listed under `origin` and `name`, so the other pages of this top page reach it.
    pub(crate) fn add_broadcast_port(&self, o: E::Obj, origin: &str, name: &str) -> R<E, ()> {
        let mut s = self.sched.borrow_mut();
        if s.ports.len() >= s.limits.max_ports {
            return Err(self.lim("message-ports"));
        }
        let mut p = Port::new(None, true);
        if let Some(hub) = self.kids.hub() {
            let end = hub.new_end(Some(self.kids.page.get()));
            hub.join(origin, name, end);
            p.me = Some(end);
            s.ends.insert(end, o);
        }
        s.ports.insert(o, p);
        Ok(())
    }
}

fn port_post_message<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let port = d.port_of(s, this)?;
    let Some(v) = a.get(0) else {
        return Err(s.type_error("Failed to execute 'postMessage' on 'MessagePort': 1 argument required, but only 0 present."));
    };
    let transfer = arg_s::<E>(s, a, 1);
    let list = d.transfer_arg(s, transfer, Some(port))?;
    let remote = d.sched.borrow().ports.get(&port).and_then(|p| p.remote);
    if let Some(end) = remote {
        post_remote(d, s, v, &list, end)?;
        return Ok(s.undefined());
    }
    let (data, bytes, moved) = d.clone_payload(s, v, &list)?;
    let data = s.engine().raw(data);
    let now = d.now_ms();
    let target = {
        let sc = d.sched.borrow();
        let Some(p) = sc.ports.get(&port) else { return Ok(s.undefined()) };
        let Some(peer) = p.peer else { return Ok(s.undefined()) };
        if sc.queued >= sc.limits.max_queued_messages {
            return Err(d.lim_s(s, "messages"));
        }
        if sc.queued_bytes.saturating_add(bytes) > sc.limits.max_queued_message_bytes {
            return Err(d.lim_s(s, "message-bytes"));
        }
        peer
    };
    let enabled = d.sched.borrow().ports[&target].enabled;
    let key = if enabled { Some(lift::<E, _>(s, d.schedule(now, Task::Deliver(target)))?) } else { None };
    let mut sc = d.sched.borrow_mut();
    sc.queued += 1;
    sc.queued_bytes += bytes;
    let t = sc.ports.get_mut(&target).expect("checked");
    t.inbox.push_back(Msg { error: false, data, bytes, ports: moved, from: None });
    t.keys.extend(key);
    Ok(s.undefined())
}

/// `postMessage` of a port whose peer is in another page: the message goes to the hub as data. A missing end drops it.
fn post_remote<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, v: Local<'s>, list: &[E::Obj], end: u64) -> Res<'s, ()> {
    let Some(hub) = d.kids.hub() else { return Ok(()) };
    if hub.wires() >= d.max_messages() {
        return Err(d.lim_s(s, "messages"));
    }
    let mut cloned = crate::browser_navigation_state::clone_state_with(d, s, v, list)?;
    d.export_ports(s, &mut cloned)?;
    let bytes = 16usize.saturating_add(cloned.cost());
    let max_bytes = d.sched.borrow().limits.max_queued_message_bytes;
    if let Err((w, limit)) = hub.push(end, Wire { cloned, bytes, origin: None, error: false }, d.max_messages(), max_bytes) {
        hub.release(w.cloned.moved());
        if let Some(limit) = limit {
            return Err(d.lim_s(s, limit));
        }
    }
    Ok(())
}

fn port_start<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let port = d.port_of(s, this)?;
    lift::<E, _>(s, d.start_port(port))?;
    Ok(s.undefined())
}

fn port_close<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let port = d.port_of(s, this)?;
    let mut sc = d.sched.borrow_mut();
    let p = sc.ports.get_mut(&port).expect("checked");
    let (peer, me) = (p.peer.take(), p.me.take());
    p.remote = None;
    if let Some(q) = peer.and_then(|q| sc.ports.get_mut(&q)) {
        q.peer = None;
    }
    if let Some(e) = me {
        sc.ends.remove(&e);
        if let Some(h) = d.kids.hub() {
            h.remove_end(e);
        }
    }
    Ok(s.undefined())
}

fn port_onmessage<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let port = d.port_of(s, this)?;
    let Some(id) = d.sched.borrow().ports[&port].handler else { return Ok(s.null()) };
    let st = d.st.borrow();
    match st.listeners.get(&Target::Obj(port)).and_then(|v| v.iter().find(|l| l.id == id)) {
        Some(l) => Ok(s.traced(&l.cb)),
        None => Ok(s.null()),
    }
}

fn set_port_onmessage<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let port = d.port_of(s, this)?;
    let v = arg_s::<E>(s, a, 0);
    let cb = s.is_callable(v).then_some(v);
    let t = Target::Obj(port);
    let old = d.sched.borrow().ports[&port].handler;
    {
    let mut st = d.st.borrow_mut();
    let st = &mut *st;
    let existing = old.and_then(|id| st.listeners.get(&t).and_then(|v| v.iter().position(|l| l.id == id)));
    match (existing, cb) {
        (Some(i), Some(cb)) => {
            s.store(&mut st.listeners.get_mut(&t).expect("found")[i].cb, cb);
            d.own_listeners(st, s.engine(), t);
        }
        (Some(i), None) => {
            let v = st.listeners.get_mut(&t).expect("found");
            v.remove(i);
            if v.removable() {
                st.listeners.remove(&t);
            }
            st.n_listeners -= 1;
            d.sched.borrow_mut().ports.get_mut(&port).expect("checked").handler = None;
        }
        (None, Some(cb)) => {
            let list = st.listeners.entry(t).or_default();
            st.next_id += 1;
            let id = st.next_id;
            list.push(Listener { id, ty: "message".into(), cb: s.trace_ref(cb), capture: false, once: false, passive: false, handler: false });
            st.n_listeners += 1;
            d.own_listeners(st, s.engine(), t);
            d.sched.borrow_mut().ports.get_mut(&port).expect("checked").handler = Some(id);
        }
        (None, None) => {}
    }
    }
    if cb.is_some() {
        lift::<E, _>(s, d.start_port(port))?;
    }
    Ok(s.undefined())
}

// ------------------------------------------------------------------------------------------ MessageEvent

fn msg_event<'s, T, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, f: impl FnOnce(&mut MsgEvent<E>) -> T) -> Res<'s, T> {
    if let Some(o) = obj_id::<E>(s, this)
        && let Some(e) = d.sched.borrow_mut().msg_events.get_mut(&o)
    {
        return Ok(f(e));
    }
    Err(s.type_error("Illegal invocation"))
}

/// The local of a raw value that the scheduler holds.
fn local_of<'s, E: Eng>(s: &mut Sc<'s, E>, v: E::Raw) -> Local<'s> {
    bare_js_api::Engine::raw_local(s.engine(), &v)
}

fn msg_data<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let v = msg_event(d, s, this, |e| e.data)?;
    Ok(local_of::<E>(s, v))
}

fn msg_empty<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    msg_event(d, s, this, |_| ())?;
    d.js_str_s(s, "")
}

fn msg_origin<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let (win, from) = msg_event(d, s, this, |e| (e.win, e.from.as_ref().map(|f| f.origin.clone())))?;
    d.js_str_s(s, &from.unwrap_or_else(|| if win { d.window_origin() } else { String::new() }))
}

fn msg_source<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let (win, from) = msg_event(d, s, this, |e| (e.win, e.from.as_ref().map(|f| f.source)))?;
    Ok(match from {
        Some(Some(src)) => d.obj_local(s, src),
        None if win => s.global(),
        _ => s.null(),
    })
}

fn msg_ports<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    if let Some(v) = msg_event(d, s, this, |e| e.ports)? {
        return Ok(local_of::<E>(s, v));
    }
    let moved: Vec<E::Obj> = msg_event(d, s, this, |e| e.moved.to_vec())?;
    let items: Vec<Local<'s>> = moved.into_iter().map(|o| d.obj_local(s, o)).collect();
    let arr = s.new_array(&items)?;
    s.set_integrity(arr, true)?;
    let raw = bare_js_api::Engine::raw(s.engine(), arr);
    msg_event(d, s, this, |e| e.ports = Some(raw))?;
    Ok(arr)
}

// ------------------------------------------------------------------------------------------ the driver

impl<E: Eng> Browser<E> {
    /// Limits of the scheduler. Set them before scripts run.
    pub fn set_sched_limits(&mut self, l: SchedLimits) {
        self.dom.sched.borrow_mut().limits = l;
    }

    /// Switch to a virtual clock that starts at the current time and moves only with `advance_to` / `advance_time`.
    pub fn use_virtual_clock(&mut self) {
        let now = self.dom.now_ms();
        self.dom.sched.borrow_mut().virtual_now = Some(now);
        // The benchmark clock (`bare_net::vclock`) is one for the process: `Date.now()` reads it too, and a read takes a little time.
        if bare_net::vclock::on() {
            let _ = self.it.set_wall_clock(WallClock::Host);
        }
    }

    /// Like `use_virtual_clock`, starting at `t` ms. `t` must not be before the time the page has seen: the virtual time, or the last
    /// reading of the monotonic clock. Time never goes back for the page. Real time that passed before its first reading is not a
    /// reading, so the start does not depend on how long building the page took.
    pub fn use_virtual_clock_at(&mut self, t: f64) -> R<E, ()> {
        let seen = {
            let s = self.dom.sched.borrow();
            s.virtual_now.unwrap_or(s.last_read.get())
        };
        if !t.is_finite() || t < seen {
            return Err(Fault::Unsupported("the virtual clock cannot start before the current time"));
        }
        self.dom.sched.borrow_mut().virtual_now = Some(t);
        Ok(())
    }

    /// True after `use_virtual_clock`: the driver moves time, nothing sleeps.
    pub fn uses_virtual_clock(&self) -> bool {
        self.dom.sched.borrow().virtual_now.is_some()
    }

    /// The wall clock that `Date.now()` and `new Date()` read, in ms since 1970-01-01T00:00:00Z. The default is the system clock.
    /// It is separate from the scheduler clock above (`performance.now()`, timers), which counts from the time origin: neither
    /// one moves the other. `use_virtual_clock` does not touch it.
    pub fn wall_clock(&self) -> WallClock {
        self.it.wall_clock()
    }

    /// Fix the wall clock at `epoch_ms` (a whole number of ms within +-8.64e15, else `Unsupported`). It stays there until the driver
    /// sets another value. It may move backward, as a real wall clock can. For deterministic tests.
    pub fn use_virtual_wall_clock_at(&mut self, epoch_ms: f64) -> R<E, ()> {
        self.it.set_wall_clock(WallClock::Virtual(epoch_ms))
    }

    /// Back to the system clock.
    pub fn use_system_wall_clock(&mut self) {
        self.it.set_wall_clock(WallClock::System).expect("the system clock is always valid");
    }

    /// Milliseconds since the time origin (what `performance.now()` gives now).
    pub fn now(&self) -> f64 {
        self.dom.now_ms()
    }

    /// Due time of the earliest queued task.
    pub fn next_scheduled_due(&self) -> Option<f64> {
        let own = self.own_scheduled_due();
        if !self.dom.kids.any() {
            return own;
        }
        // The tasks of the child pages count too (`browser_child.rs`), on this page's clock.
        match (own, self.dom.kids.next_due()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    fn own_scheduled_due(&self) -> Option<f64> {
        match (self.dom.next_due(), self.shared_wait_due()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    fn shared_wait_due(&self) -> Option<f64> {
        let delay = self.it.shared_wait_delay()?;
        // The virtual scheduler can advance its own timers only. Waiter timeouts
        // use a real monotonic clock shared by agents.
        if !delay.is_zero() && self.uses_virtual_clock() {
            return None;
        }
        Some(self.now() + delay.as_secs_f64() * 1000.0)
    }

    /// Does a queued task due at `limit` ms or before keep the page from being settled? See "Settled" in the header.
    pub fn blocks_settle(&self, limit: f64) -> bool {
        self.blocks_settle_known(limit, None)
    }

    /// The rendering steps that ran, and the DOM changes of the last one if it is known and queued no work.
    pub fn frame_level(&self) -> (u64, Option<u64>) {
        let s = self.dom.sched.borrow();
        (s.frames, s.frame_level)
    }

    /// The driver acts on the page: an interval faster than a frame may answer it, so its next run is waited for.
    pub fn judge_fast(&self) {
        self.dom.sched.borrow_mut().timers.values_mut().filter(|t| t.quiet_ms > 0).for_each(|t| t.idle = false);
    }

    /// `blocks_settle`, for a caller that waited for the frame loop before: a loop that changes no more than `known` in a frame (and
    /// the changes that a quiet one may make) does not block.
    pub fn blocks_settle_known(&self, limit: f64, known: Option<u64>) -> bool {
        if self.shared_wait_due().is_some_and(|due| due <= limit) {
            return true;
        }
        let s = self.dom.sched.borrow();
        let known_loop = known.is_some_and(|k| s.frame_level.is_some_and(|l| l <= k + QUIET_CHANGES));
        s.tasks.iter().take_while(|(k, _)| f64::from_bits(k.0) <= limit).any(|(_, t)| !s.skips(t) && !(known_loop && matches!(t, Task::Render))) || self.dom.kids.blocks(&self.dom, limit)
    }

    /// For `BARE_NET_TRACE`: the first queued task due at `limit` ms or before that blocks the settle, and its due time.
    pub fn settle_blocker(&self, limit: f64) -> Option<(String, f64)> {
        let s = self.dom.sched.borrow();
        let (k, t) = s.tasks.iter().take_while(|(k, _)| f64::from_bits(k.0) <= limit).find(|(_, t)| !s.skips(t))?;
        let what = match t {
            Task::Timer(id) => s.timers.get(id).map_or("timer".into(), |t| format!("timer interval={:?} period={}", t.interval, t.period)),
            t => format!("{t:?}"),
        };
        Some((what, f64::from_bits(k.0)))
    }

    /// What the settle rule skips and leaves queued: the period (ms) of each such recurring timer in due order, and whether a quiet
    /// animation frame loop is queued.
    pub fn idle_left(&self) -> (Vec<u32>, bool, usize) {
        let s = self.dom.sched.borrow();
        let mut timers = Vec::new();
        let mut frames = false;
        let mut idle = 0;
        for t in s.tasks.values() {
            #[cfg(test)]
            IDLE_VISITS.with(|n| n.set(n.get() + 1));
            match t {
                Task::Timer(id) if s.skips(t) => timers.extend(s.timers.get(id).map(|t| t.interval.unwrap_or(t.period))),
                Task::Render => frames = s.frame_idle,
                Task::Idle if s.skips(t) => idle = self.dom.idle_count(),
                _ => {}
            }
        }
        (timers, frames, idle)
    }

    pub fn sched_stats(&self) -> SchedStats {
        let s = self.dom.sched.borrow();
        SchedStats {
            timers: s.timers.len(),
            tasks: s.tasks.len(),
            ports: s.ports.len(),
            queued_messages: s.queued,
            queued_message_bytes: s.queued_bytes,
            message_events: s.msg_events.len(),
            halted: s.halted.is_some(),
        }
    }

    /// Run at most `max_tasks` tasks that are due on the current clock, oldest first, then return. It does not wait.
    /// A task that throws is reported and the pump goes on. Any other error ends the pump and every later pump
    /// returns it without running JS. Collect between pumps in a long run (events are freed only by `collect`).
    pub fn run_scheduled_tasks(&mut self, max_tasks: usize) -> R<E, Pump> {
        self.pump(max_tasks, None)
    }

    /// Virtual clock only: run every task due up to time `t` (ms), stepping the clock to each task's due time,
    /// then set the clock to `t`. Stops early at `max_tasks` (`capped`); call again to go on.
    pub fn advance_to(&mut self, t: f64, max_tasks: usize) -> R<E, Pump> {
        if !t.is_finite() || t < 0.0 {
            return Err(Fault::Unsupported("advance_to needs a finite non-negative time"));
        }
        if self.dom.sched.borrow().virtual_now.is_none() {
            return Err(Fault::Unsupported("advance_to on the monotonic clock"));
        }
        self.pump(max_tasks, Some(t))
    }

    /// `advance_to(now + ms)`.
    pub fn advance_time(&mut self, ms: f64, max_tasks: usize) -> R<E, Pump> {
        let t = self.dom.now_ms() + ms;
        self.advance_to(t, max_tasks)
    }

    fn pump(&mut self, max: usize, target: Option<f64>) -> R<E, Pump> {
        let dom = self.dom.clone();
        if let Some(e) = dom.sched.borrow().halted {
            return Err(e);
        }
        let was = std::mem::replace(&mut dom.st.borrow_mut().driver, true);
        let r = self.pump_inner(&dom, max, target);
        dom.st.borrow_mut().driver = was;
        if let Err(e) = r {
            dom.sched.borrow_mut().halted = Some(e);
        }
        r
    }

    fn pump_inner(&mut self, dom: &Dom<E>, max: usize, target: Option<f64>) -> R<E, Pump> {
        let mut ids = bare_observe::process::context();
        ids.document = self.observe_document;
        let _context = bare_observe::process::enter(ids);
        let _observe = bare_observe::process::span("scheduler", "pump");
        dom.motion_time_free();
        // An empty queue can still carry a sticky failed-job error.
        self.it.host_scope_o(|it| it.host_checkpoint().map(|_| ()))?;
        let mut ran = 0usize;
        let mut capped = false;
        loop {
            let upto = target.unwrap_or_else(|| dom.now_ms());
            // A rendering step is due at the next frame of the grid after a change that observers could see.
            if !dom.basics.hidden.get() && dom.frame_wanted() | dom.motion_wants_frame() {
                dom.want_frame()?;
            }
            if dom.scroll_wants_task() {
                dom.schedule(dom.now_ms() + 16.0, Task::Scroll)?;
            }
            if ran >= max {
                capped = dom.next_due().is_some_and(|d| d <= upto)
                    || self.it.shared_wait_delay().is_some_and(|delay| delay.is_zero());
                break;
            }
            if self.it.shared_wait_delay().is_some_and(|delay| delay.is_zero())
                && self.it.host_scope_o(|it| {
                    if !it.deliver_shared_wait()? {
                        return Ok(false);
                    }
                    it.host_checkpoint()?;
                    Ok(true)
                })?
            {
                ran += 1;
                continue;
            }
            let Some((due, run)) = dom.pop_due(upto) else { break };
            if target.is_some() {
                dom.move_clock(due);
            }
            let counted = !matches!(run, Run::Nothing);
            if counted {
                ran += 1;
            }
            {
                let _task = bare_observe::process::span("scheduler", "task");
                dom.run_task(&mut self.it, run)?;
            }
            dom.motion_time_free();
            // No script runs and no host call is on the stack: the nodes of dead trees can go back to the arena.
            dom.reclaim(false);
            // On the benchmark clock a task takes time: more tasks become due, and a reply that was on its way arrives.
            if counted && bare_net::vclock::on() {
                bare_net::vclock::advance_by(bare_net::vclock::TASK_MS);
            }
        }
        if let Some(t) = target
            && !capped
        {
            dom.move_clock(t);
        }
        bare_observe::process::emit("scheduler", "pump_result", || {
            use bare_observe::{Field, Scalar};
            let s = dom.sched.borrow();
            [Field("ran", Scalar::U64(ran as u64)), Field("capped", Scalar::Bool(capped)),
             Field("tasks", Scalar::U64(s.tasks.len() as u64)), Field("messages", Scalar::U64(s.queued as u64)),
             Field("message_bytes", Scalar::U64(s.queued_bytes as u64))]
        });
        Ok(Pump { ran, capped, next_due: self.own_scheduled_due() })
    }
}

// ------------------------------------------------------------------------------------------ arena reclaim (`browser_reclaim.rs`)

/// The nodes that queued tasks name.
pub(crate) fn held<E: Eng>(d: &Dom<E>, out: &mut Vec<NodeId>) {
    out.extend(d.sched.borrow().tasks.values().filter_map(|t| match t {
        Task::Select(n) | Task::SelectionChange(n) | Task::Media(n, ..) | Task::Toggle(n, ..) => Some(*n),
        _ => None,
    }));
}
