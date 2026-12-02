//! The generators of the original (`rrule._iter`, `rruleset._iter`, `_iter_cached`, `xafter`)
//! as lazy iterator objects: nothing runs until the first `next()`.

use dateutil_port_core::rrule::{
    ordinal_to_ymd, Batch, Fault, Machine, Params, Tm, DAILY, HOURLY, MONTHLY, WEEKLY, YEARLY,
};
use pyo3::exceptions::{PyKeyError, PyTypeError};
use pyo3::prelude::*;
use pyo3::pyclass::CompareOp;
use pyo3::types::PyIterator;

use super::{clamped, dt_attr, fault_err, num, nums, opt_nums, with_easter};
use crate::mods::tz_core::{type_name, Obj};

type Pyo = Py<PyAny>;

/// A Python generator object.
#[pyclass(name = "generator", module = "builtins")]
pub(crate) struct Gen {
    state: State,
}

enum State {
    RRule(Box<RRuleGen>),
    Set(SetGen),
    Cached(CachedGen),
    XAfter(XAfterGen),
    Finished,
}

impl Gen {
    pub(crate) fn rrule(rr: Pyo) -> Self {
        Gen {
            state: State::RRule(Box::new(RRuleGen { rr, run: None })),
        }
    }

    pub(crate) fn set(rs: Pyo) -> Self {
        Gen {
            state: State::Set(SetGen { rs, run: None }),
        }
    }

    pub(crate) fn cached(rr: Pyo) -> Self {
        Gen {
            state: State::Cached(CachedGen { rr, run: None }),
        }
    }

    pub(crate) fn xafter(rr: Pyo, dt: Pyo, count: Pyo, inc: Pyo) -> Self {
        Gen {
            state: State::XAfter(XAfterGen {
                rr,
                dt,
                count,
                inc,
                run: None,
            }),
        }
    }
}

#[pymethods]
impl Gen {
    fn __iter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    fn __next__(&mut self, py: Python<'_>) -> PyResult<Option<Pyo>> {
        let r = match &mut self.state {
            State::RRule(g) => g.next(py),
            State::Set(g) => g.next(py),
            State::Cached(g) => g.next(py),
            State::XAfter(g) => g.next(py),
            State::Finished => return Ok(None),
        };
        match r {
            Ok(Some(o)) => Ok(Some(o)),
            Ok(None) | Err(_) => {
                self.state = State::Finished;
                r
            }
        }
    }
}

// ---------------------------------------------------------------------------
// rrule._iter
// ---------------------------------------------------------------------------

struct RRuleGen {
    rr: Pyo,
    run: Option<Run>,
}

enum Cursor {
    Plain {
        yearordinal: i128,
        days: Vec<i128>,
        times: Vec<Tm>,
        di: usize,
        ti: usize,
        date: Option<(i128, i128, i128)>,
    },
    Pos {
        items: Vec<(i128, Tm)>,
        idx: usize,
    },
}

struct Run {
    machine: Machine,
    until: Option<Pyo>,
    dtstart: Pyo,
    tz: Pyo,
    count: Option<Pyo>,
    total: i128,
    cur: Option<Cursor>,
    batches: u64,
    bad_interval: Option<String>,
    bad_setpos: Option<String>,
    done: bool,
}

fn freq_value(o: &Obj<'_>) -> PyResult<i64> {
    let n = num(o);
    if (0..=6).contains(&n) && n != i128::MIN {
        return Ok(n as i64);
    }
    Err(PyKeyError::new_err((o.clone().unbind(),)))
}

fn seq_num(o: &Obj<'_>) -> PyResult<Vec<i128>> {
    if o.is_none() {
        Ok(Vec::new())
    } else {
        nums(o)
    }
}

/// The message of the error the original raises when `interval` is not an integer.
fn bad_interval_message(freq: i64, interval: &Obj<'_>) -> String {
    let t = type_name(interval);
    let is_float = t == "float";
    match freq {
        YEARLY | DAILY => {
            if is_float {
                "'float' object cannot be interpreted as an integer".to_string()
            } else {
                format!("unsupported operand type(s) for +=: 'int' and '{t}'")
            }
        }
        MONTHLY => {
            if is_float {
                "slice indices must be integers or None or have an __index__ method".to_string()
            } else {
                format!("unsupported operand type(s) for +=: 'int' and '{t}'")
            }
        }
        WEEKLY => {
            if is_float {
                "'float' object cannot be interpreted as an integer".to_string()
            } else if matches!(t.as_str(), "str" | "bytes" | "bytearray" | "tuple" | "list") {
                // `interval * 7` repeats the sequence; the `+` with an int then fails.
                format!("unsupported operand type(s) for +: 'int' and '{t}'")
            } else {
                format!("unsupported operand type(s) for *: '{t}' and 'int'")
            }
        }
        HOURLY => {
            if is_float {
                "'float' object cannot be interpreted as an integer".to_string()
            } else {
                format!("unsupported operand type(s) for +: 'int' and '{t}'")
            }
        }
        _ => format!("'{t}' object cannot be interpreted as an integer"),
    }
}

/// `self.eastermask[eyday + offset] = 1` for an offset that is not an int.
fn check_easter_offset(off: &Obj<'_>) -> PyResult<()> {
    if off.is_instance_of::<pyo3::types::PyInt>() {
        return Ok(());
    }
    let py = off.py();
    let sum = 0_i64.into_pyobject(py)?.into_any().add(off)?;
    if sum.is_instance_of::<pyo3::types::PyInt>() || sum.hasattr("__index__")? {
        return Ok(());
    }
    Err(PyTypeError::new_err(format!(
        "list indices must be integers or slices, not {}",
        type_name(&sum)
    )))
}

impl RRuleGen {
    fn init(&self, py: Python<'_>) -> PyResult<Run> {
        let rr = self.rr.bind(py);
        let dtstart = rr.getattr("_dtstart")?;
        let tt = dtstart.call_method0("timetuple")?;
        let mut start = [0i128; 6];
        for (k, slot) in start.iter_mut().enumerate() {
            *slot = num(&tt.get_item(k)?);
        }
        let freq_o = rr.getattr("_freq")?;
        let interval_o = rr.getattr("_interval")?;
        let wkst_o = rr.getattr("_wkst")?;
        let until = rr.getattr("_until")?;
        let bymonth = rr.getattr("_bymonth")?;
        let byweekno = rr.getattr("_byweekno")?;
        let byyearday = rr.getattr("_byyearday")?;
        let byweekday = rr.getattr("_byweekday")?;
        let byeaster = rr.getattr("_byeaster")?;
        let bymonthday = rr.getattr("_bymonthday")?;
        let bynmonthday = rr.getattr("_bynmonthday")?;
        let bysetpos = rr.getattr("_bysetpos")?;
        let byhour = rr.getattr("_byhour")?;
        let byminute = rr.getattr("_byminute")?;
        let bysecond = rr.getattr("_bysecond")?;
        let mut p = Params {
            interval: 1,
            ..Params::default()
        };
        let mut bad_interval = None;
        if interval_o.is_instance_of::<pyo3::types::PyInt>() {
            p.interval = clamped(&interval_o);
        } else {
            bad_interval = Some(String::new());
        }
        p.wkst = clamped(&wkst_o);
        p.bymonth = seq_num(&bymonth)?;
        p.byweekno = seq_num(&byweekno)?;
        p.byyearday = seq_num(&byyearday)?;
        if byeaster.is_truthy()? {
            for off in byeaster.try_iter()? {
                check_easter_offset(&off?)?;
            }
        }
        p.byeaster = seq_num(&byeaster)?;
        p.bymonthday = seq_num(&bymonthday)?;
        p.bynmonthday = seq_num(&bynmonthday)?;
        let mut bad_setpos = None;
        if bysetpos.is_truthy()? {
            for pos in bysetpos.try_iter()? {
                let pos = pos?;
                if !pos.is_instance_of::<pyo3::types::PyInt>() && !pos.hasattr("__index__")? {
                    bad_setpos = Some(format!(
                        "list indices must be integers or slices, not {}",
                        type_name(&pos)
                    ));
                    break;
                }
            }
        }
        p.bysetpos = seq_num(&bysetpos)?;
        p.byweekday = seq_num(&byweekday)?;
        let bynw = rr.getattr("_bynweekday")?;
        if !bynw.is_none() {
            for pair in bynw.try_iter()? {
                let pair = pair?;
                p.bynweekday
                    .push((num(&pair.get_item(0)?), num(&pair.get_item(1)?)));
            }
        }
        p.byhour = opt_nums(&byhour)?;
        p.byminute = opt_nums(&byminute)?;
        p.bysecond = opt_nums(&bysecond)?;
        p.start = start;
        let ts = rr.getattr("_timeset")?;
        let timeset_in = if ts.is_none() {
            Vec::new()
        } else {
            let mut v: Vec<Tm> = Vec::new();
            for t in ts.try_iter()? {
                let t = t?;
                v.push((
                    num(&t.getattr("hour")?),
                    num(&t.getattr("minute")?),
                    num(&t.getattr("second")?),
                ));
            }
            v
        };
        p.timeset = timeset_in;
        // `{YEARLY: ...}[freq]` raises KeyError for anything else.
        let freq = freq_value(&freq_o);
        let freq = match freq {
            Ok(f) => f,
            Err(e) => {
                // The original first rebuilds the iteration info; errors there come first.
                p.freq = YEARLY;
                let mut probe = p.clone();
                probe.interval = 1;
                with_easter(py, |ez| Machine::new(probe, ez).map(|_| ()))?;
                return Err(e);
            }
        };
        p.freq = freq;
        if bad_interval.is_some() {
            bad_interval = Some(bad_interval_message(freq, &interval_o));
        }
        let machine = with_easter(py, |ez| Machine::new(p, ez))?;
        let count = rr.getattr("_count")?;
        Ok(Run {
            machine,
            until: if until.is_truthy()? {
                Some(until.unbind())
            } else {
                None
            },
            dtstart: dtstart.clone().unbind(),
            tz: rr.getattr("_tzinfo")?.unbind(),
            count: if count.is_none() {
                None
            } else {
                Some(count.unbind())
            },
            total: 0,
            cur: None,
            batches: 0,
            bad_interval,
            bad_setpos,
            done: false,
        })
    }

    fn finish(&mut self, py: Python<'_>) -> PyResult<Option<Pyo>> {
        if let Some(run) = &mut self.run {
            run.done = true;
            let total = run.total;
            self.rr.bind(py).setattr("_len", total)?;
        }
        Ok(None)
    }

    fn next(&mut self, py: Python<'_>) -> PyResult<Option<Pyo>> {
        if self.run.is_none() {
            self.run = Some(self.init(py)?);
        }
        loop {
            let Some(run) = self.run.as_mut() else {
                return Ok(None);
            };
            if run.done {
                return Ok(None);
            }
            let cand = run.next_candidate();
            match cand {
                Err(f) => return Err(fault_err(f)),
                Ok(Some((ordinal, tm))) => {
                    let res = make_datetime(py, ordinal, tm, run.tz.bind(py))?;
                    if let Some(u) = &run.until {
                        if res.rich_compare(u.bind(py), CompareOp::Gt)?.is_truthy()? {
                            return self.finish(py);
                        }
                    }
                    if res
                        .rich_compare(run.dtstart.bind(py), CompareOp::Ge)?
                        .is_truthy()?
                    {
                        if let Some(c) = run.count.take() {
                            let c = c.bind(py).sub(1).map_err(|e| {
                                if e.is_instance_of::<PyTypeError>(py) {
                                    let m = e.value(py).to_string();
                                    if let Some(rest) =
                                        m.strip_prefix("unsupported operand type(s) for -:")
                                    {
                                        return PyTypeError::new_err(format!(
                                            "unsupported operand type(s) for -=:{rest}"
                                        ));
                                    }
                                }
                                e
                            })?;
                            let neg = c.rich_compare(0, CompareOp::Lt)?.is_truthy()?;
                            run.count = Some(c.unbind());
                            if neg {
                                return self.finish(py);
                            }
                        }
                        run.total += 1;
                        return Ok(Some(res.unbind()));
                    }
                }
                Ok(None) => {
                    py.check_signals()?;
                    if run.batches == 0 {
                        if let Some(msg) = &run.bad_setpos {
                            return Err(PyTypeError::new_err(msg.clone()));
                        }
                    }
                    if run.batches > 0 {
                        if let Some(msg) = &run.bad_interval {
                            return Err(PyTypeError::new_err(msg.clone()));
                        }
                    }
                    let b = with_easter(py, |ez| run.machine.next_batch(ez))?;
                    run.batches += 1;
                    match b {
                        None => return self.finish(py),
                        Some(b) => run.cur = Some(Cursor::new(b)),
                    }
                }
            }
        }
    }
}

impl Cursor {
    fn new(b: Batch) -> Cursor {
        match b {
            Batch::Plain {
                yearordinal,
                days,
                times,
            } => Cursor::Plain {
                yearordinal,
                days,
                times,
                di: 0,
                ti: 0,
                date: None,
            },
            Batch::Pos(items) => Cursor::Pos { items, idx: 0 },
        }
    }
}

impl Run {
    /// The next `(ordinal, time)` of the current batch, `None` when it is exhausted.
    fn next_candidate(&mut self) -> Result<Option<(i128, Tm)>, Fault> {
        let Some(cur) = self.cur.as_mut() else {
            return Ok(None);
        };
        match cur {
            Cursor::Pos { items, idx } => {
                let r = items.get(*idx).copied();
                *idx += 1;
                if r.is_none() {
                    self.cur = None;
                }
                Ok(r)
            }
            Cursor::Plain {
                yearordinal,
                days,
                times,
                di,
                ti,
                date,
            } => loop {
                let Some(&i) = days.get(*di) else {
                    self.cur = None;
                    return Ok(None);
                };
                let ordinal = *yearordinal + i;
                if date.is_none() {
                    *date = Some(ordinal_to_ymd(ordinal)?);
                }
                if let Some(&tm) = times.get(*ti) {
                    *ti += 1;
                    return Ok(Some((ordinal, tm)));
                }
                *di += 1;
                *ti = 0;
                *date = None;
            },
        }
    }
}

fn make_datetime<'py>(py: Python<'py>, ordinal: i128, tm: Tm, tz: &Obj<'py>) -> PyResult<Obj<'py>> {
    let (y, m, d) = ordinal_to_ymd(ordinal).map_err(fault_err)?;
    dt_attr(py, "datetime")?.call1((
        y as i64,
        m as i64,
        d as i64,
        tm.0 as i64,
        tm.1 as i64,
        tm.2 as i64,
        0,
        tz,
    ))
}

// ---------------------------------------------------------------------------
// rruleset._iter
// ---------------------------------------------------------------------------

struct SetGen {
    rs: Pyo,
    run: Option<SetRun>,
}

struct Item {
    dt: Pyo,
    gen: Pyo,
    /// Which list the item belongs to: 0 for `rlist`, 1 for `exlist`.
    which: u8,
}

struct SetRun {
    items: Vec<Item>,
    rlist: Vec<usize>,
    exlist: Vec<usize>,
    lastdt: Option<Pyo>,
    total: i128,
    pending: Option<usize>,
}

fn lt(py: Python<'_>, items: &[Item], a: usize, b: usize) -> PyResult<bool> {
    match (items.get(a), items.get(b)) {
        (Some(x), Some(y)) => {
            x.dt.bind(py)
                .rich_compare(y.dt.bind(py), CompareOp::Lt)?
                .is_truthy()
        }
        _ => Ok(false),
    }
}

fn sift_down(
    py: Python<'_>,
    heap: &mut [usize],
    items: &[Item],
    startpos: usize,
    mut pos: usize,
) -> PyResult<()> {
    let Some(&newitem) = heap.get(pos) else {
        return Ok(());
    };
    while pos > startpos {
        let parentpos = (pos - 1) >> 1;
        let parent = heap[parentpos];
        if lt(py, items, newitem, parent)? {
            heap[pos] = parent;
            pos = parentpos;
            continue;
        }
        break;
    }
    heap[pos] = newitem;
    Ok(())
}

fn sift_up(py: Python<'_>, heap: &mut [usize], items: &[Item], mut pos: usize) -> PyResult<()> {
    let endpos = heap.len();
    let startpos = pos;
    let Some(&newitem) = heap.get(pos) else {
        return Ok(());
    };
    let mut childpos = 2 * pos + 1;
    while childpos < endpos {
        let rightpos = childpos + 1;
        if rightpos < endpos && !lt(py, items, heap[childpos], heap[rightpos])? {
            childpos = rightpos;
        }
        heap[pos] = heap[childpos];
        pos = childpos;
        childpos = 2 * pos + 1;
    }
    heap[pos] = newitem;
    sift_down(py, heap, items, startpos, pos)
}

fn heapify(py: Python<'_>, heap: &mut [usize], items: &[Item]) -> PyResult<()> {
    for i in (0..heap.len() / 2).rev() {
        sift_up(py, heap, items, i)?;
    }
    Ok(())
}

fn heapreplace(py: Python<'_>, heap: &mut [usize], items: &[Item], item: usize) -> PyResult<()> {
    if let Some(first) = heap.first_mut() {
        *first = item;
    }
    sift_up(py, heap, items, 0)
}

impl SetRun {
    fn list(&mut self, which: u8) -> &mut Vec<usize> {
        if which == 0 {
            &mut self.rlist
        } else {
            &mut self.exlist
        }
    }

    /// `_genitem(genlist, gen)`.
    fn add(&mut self, py: Python<'_>, which: u8, gen: &Bound<'_, PyIterator>) -> PyResult<()> {
        if let Some(r) = gen.clone().next() {
            let dt = r?;
            let id = self.items.len();
            self.items.push(Item {
                dt: dt.unbind(),
                gen: gen.clone().into_any().unbind(),
                which,
            });
            self.list(which).push(id);
        }
        let _ = py;
        Ok(())
    }

    /// `next(item)`.
    fn advance(&mut self, py: Python<'_>, id: usize) -> PyResult<()> {
        let Some(item) = self.items.get(id) else {
            return Ok(());
        };
        let which = item.which;
        let gen = item.gen.bind(py).clone();
        let mut it = gen.cast::<PyIterator>()?.clone();
        match it.next() {
            Some(r) => {
                let dt = r?;
                if let Some(item) = self.items.get_mut(id) {
                    item.dt = dt.unbind();
                }
                Ok(())
            }
            None => {
                let first_is_self = self.list(which).first() == Some(&id);
                if first_is_self {
                    // heapq.heappop
                    let mut heap = std::mem::take(self.list(which));
                    let last = heap.pop();
                    if let Some(last) = last {
                        if !heap.is_empty() {
                            if let Some(f) = heap.first_mut() {
                                *f = last;
                            }
                            sift_up(py, &mut heap, &self.items, 0)?;
                        }
                    }
                    *self.list(which) = heap;
                    Ok(())
                } else {
                    // list.remove(self): the first element equal to it goes.
                    let heap = self.list(which).clone();
                    let mut found = None;
                    for (k, &other) in heap.iter().enumerate() {
                        if other == id {
                            found = Some(k);
                            break;
                        }
                        let eq = match (self.items.get(other), self.items.get(id)) {
                            (Some(x), Some(y)) => {
                                x.dt.bind(py)
                                    .rich_compare(y.dt.bind(py), CompareOp::Eq)?
                                    .is_truthy()?
                            }
                            _ => false,
                        };
                        if eq {
                            found = Some(k);
                            break;
                        }
                    }
                    let Some(k) = found else {
                        return Err(pyo3::exceptions::PyValueError::new_err(
                            "list.remove(x): x not in list",
                        ));
                    };
                    let mut heap = heap;
                    heap.remove(k);
                    heapify(py, &mut heap, &self.items)?;
                    *self.list(which) = heap;
                    Ok(())
                }
            }
        }
    }

    fn replace_root(&mut self, py: Python<'_>, which: u8, id: usize) -> PyResult<()> {
        let mut heap = std::mem::take(self.list(which));
        let r = heapreplace(py, &mut heap, &self.items, id);
        *self.list(which) = heap;
        r
    }
}

fn dt_of<'py>(py: Python<'py>, run: &SetRun, id: usize) -> Option<Obj<'py>> {
    run.items.get(id).map(|i| i.dt.bind(py).clone())
}

impl SetGen {
    fn init(&self, py: Python<'_>) -> PyResult<SetRun> {
        let rs = self.rs.bind(py);
        let mut run = SetRun {
            items: Vec::new(),
            rlist: Vec::new(),
            exlist: Vec::new(),
            lastdt: None,
            total: 0,
            pending: None,
        };
        rs.getattr("_rdate")?.call_method0("sort")?;
        let it = rs.getattr("_rdate")?.try_iter()?;
        run.add(py, 0, &it)?;
        let mut gens = Vec::new();
        for x in rs.getattr("_rrule")?.try_iter()? {
            gens.push(x?.try_iter()?);
        }
        for g in &gens {
            run.add(py, 0, g)?;
        }
        rs.getattr("_exdate")?.call_method0("sort")?;
        let it = rs.getattr("_exdate")?.try_iter()?;
        run.add(py, 1, &it)?;
        let mut gens = Vec::new();
        for x in rs.getattr("_exrule")?.try_iter()? {
            gens.push(x?.try_iter()?);
        }
        for g in &gens {
            run.add(py, 1, g)?;
        }
        let mut r = std::mem::take(&mut run.rlist);
        heapify(py, &mut r, &run.items)?;
        run.rlist = r;
        let mut e = std::mem::take(&mut run.exlist);
        heapify(py, &mut e, &run.items)?;
        run.exlist = e;
        Ok(run)
    }

    fn next(&mut self, py: Python<'_>) -> PyResult<Option<Pyo>> {
        if self.run.is_none() {
            self.run = Some(self.init(py)?);
        }
        let rs = self.rs.clone_ref(py);
        let Some(run) = self.run.as_mut() else {
            return Ok(None);
        };
        loop {
            if let Some(ritem) = run.pending.take() {
                if let Some(dt) = dt_of(py, run, ritem) {
                    run.lastdt = Some(dt.unbind());
                }
                run.advance(py, ritem)?;
                if run.rlist.first() == Some(&ritem) {
                    run.replace_root(py, 0, ritem)?;
                }
            }
            let Some(&ritem) = run.rlist.first() else {
                rs.bind(py).setattr("_len", run.total)?;
                return Ok(None);
            };
            let Some(rdt) = dt_of(py, run, ritem) else {
                return Ok(None);
            };
            let fresh = match &run.lastdt {
                Some(l) if l.bind(py).is_truthy()? => {
                    l.bind(py).rich_compare(&rdt, CompareOp::Ne)?.is_truthy()?
                }
                _ => true,
            };
            if fresh {
                while let Some(&ex0) = run.exlist.first() {
                    if !lt(py, &run.items, ex0, ritem)? {
                        break;
                    }
                    run.advance(py, ex0)?;
                    if run.exlist.first() == Some(&ex0) {
                        run.replace_root(py, 1, ex0)?;
                    }
                }
                let emit = match run.exlist.first() {
                    None => true,
                    Some(&ex0) => match dt_of(py, run, ex0) {
                        Some(edt) => rdt.rich_compare(&edt, CompareOp::Ne)?.is_truthy()?,
                        None => true,
                    },
                };
                if emit {
                    run.total += 1;
                    run.pending = Some(ritem);
                    return Ok(Some(rdt.unbind()));
                }
                run.lastdt = Some(rdt.unbind());
            }
            run.advance(py, ritem)?;
            if run.rlist.first() == Some(&ritem) {
                run.replace_root(py, 0, ritem)?;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// rrulebase._iter_cached
// ---------------------------------------------------------------------------

struct CachedGen {
    rr: Pyo,
    run: Option<CachedRun>,
}

struct CachedRun {
    gen: Option<Pyo>,
    cache: Pyo,
    lock: Pyo,
    i: usize,
    phase2: bool,
}

impl CachedGen {
    fn next(&mut self, py: Python<'_>) -> PyResult<Option<Pyo>> {
        let rr = self.rr.bind(py).clone();
        if self.run.is_none() {
            self.run = Some(CachedRun {
                gen: Some(rr.getattr("_cache_gen")?.unbind()),
                cache: rr.getattr("_cache")?.unbind(),
                lock: rr.getattr("_cache_lock")?.unbind(),
                i: 0,
                phase2: false,
            });
        }
        let Some(run) = self.run.as_mut() else {
            return Ok(None);
        };
        if !run.phase2 {
            'blk: {
                let gen = match &run.gen {
                    Some(g) if g.bind(py).is_truthy()? => g.clone_ref(py),
                    _ => break 'blk,
                };
                let cache = run.cache.bind(py).clone();
                if run.i == cache.len()? {
                    let lock = run.lock.bind(py).clone();
                    lock.call_method0("__enter__")?;
                    let r = (|| -> PyResult<bool> {
                        if rr.getattr("_cache_complete")?.is_truthy()? {
                            return Ok(true);
                        }
                        for _ in 0..10 {
                            match gen.bind(py).call_method0("__next__") {
                                Ok(v) => {
                                    cache.call_method1("append", (v,))?;
                                }
                                Err(e)
                                    if e.is_instance_of::<pyo3::exceptions::PyStopIteration>(
                                        py,
                                    ) =>
                                {
                                    rr.setattr("_cache_gen", py.None())?;
                                    run.gen = None;
                                    rr.setattr("_cache_complete", true)?;
                                    return Ok(true);
                                }
                                Err(e) => return Err(e),
                            }
                        }
                        Ok(false)
                    })();
                    lock.call_method1("__exit__", (py.None(), py.None(), py.None()))?;
                    if r? {
                        break 'blk;
                    }
                }
                let item = cache.get_item(run.i)?;
                run.i += 1;
                return Ok(Some(item.unbind()));
            }
            run.phase2 = true;
        }
        let len = rr.getattr("_len")?;
        let i = run.i as i64;
        if i.into_pyobject(py)?
            .rich_compare(&len, CompareOp::Lt)?
            .is_truthy()?
        {
            let item = run.cache.bind(py).get_item(run.i)?;
            run.i += 1;
            return Ok(Some(item.unbind()));
        }
        Ok(None)
    }
}

// ---------------------------------------------------------------------------
// rrulebase.xafter
// ---------------------------------------------------------------------------

struct XAfterGen {
    rr: Pyo,
    dt: Pyo,
    count: Pyo,
    inc: Pyo,
    run: Option<XRun>,
}

struct XRun {
    it: Py<PyIterator>,
    inc: bool,
    n: i64,
}

impl XAfterGen {
    fn next(&mut self, py: Python<'_>) -> PyResult<Option<Pyo>> {
        if self.run.is_none() {
            let rr = self.rr.bind(py);
            let src = if rr.getattr("_cache_complete")?.is_truthy()? {
                rr.getattr("_cache")?
            } else {
                rr.clone()
            };
            let inc = self.inc.bind(py).is_truthy()?;
            let it = src.try_iter()?;
            self.run = Some(XRun {
                it: it.unbind(),
                inc,
                n: 0,
            });
        }
        let Some(run) = self.run.as_mut() else {
            return Ok(None);
        };
        let dt = self.dt.bind(py);
        let count = self.count.bind(py);
        loop {
            let Some(d) = run.it.bind(py).clone().next() else {
                return Ok(None);
            };
            let d = d?;
            let op = if run.inc {
                CompareOp::Ge
            } else {
                CompareOp::Gt
            };
            if d.rich_compare(dt, op)?.is_truthy()? {
                if !count.is_none() {
                    run.n += 1;
                    if run
                        .n
                        .into_pyobject(py)?
                        .rich_compare(count, CompareOp::Gt)?
                        .is_truthy()?
                    {
                        return Ok(None);
                    }
                }
                return Ok(Some(d.unbind()));
            }
        }
    }
}
