use std::sync::{Arc, Condvar, Mutex};

type Job = Box<dyn FnOnce() + Send + 'static>;

struct Lane {
    job: Mutex<Option<Job>>,
    cv: Condvar,
    busy: Mutex<bool>,
    done: Condvar,
}

static LANES: Mutex<Vec<Arc<Lane>>> = Mutex::new(Vec::new());

fn lane(i: usize) -> Arc<Lane> {
    let mut v = LANES.lock().unwrap();
    while v.len() <= i {
        let l = Arc::new(Lane { job: Mutex::new(None), cv: Condvar::new(), busy: Mutex::new(false), done: Condvar::new() });
        let l2 = l.clone();
        #[cfg(any(target_os = "linux", windows))]
        let li = v.len();
        std::thread::Builder::new()
            .stack_size(256 << 20)
            .spawn(move || loop {
                let f = {
                    let mut j = l2.job.lock().unwrap();
                    loop {
                        if let Some(f) = j.take() {
                            break f;
                        }
                        j = l2.cv.wait(j).unwrap();
                    }
                };
                #[cfg(target_os = "linux")]
                bind::on_job(li);
                #[cfg(windows)]
                l3pin::on_job(li);
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
                *l2.busy.lock().unwrap() = false;
                l2.done.notify_all();
            })
            .unwrap();
        v.push(l);
    }
    v[i].clone()
}

pub fn warm(n: usize) {
    #[cfg(target_os = "linux")]
    bind::set_threads(n);
    #[cfg(windows)]
    let poke = l3pin::set_threads(n);
    if n > 0 {
        lane(n - 1);
    }
    #[cfg(windows)]
    if poke {
        idle_from(n);
    }
}

#[cfg(windows)]
fn idle_from(n: usize) {
    let v: Vec<Arc<Lane>> = LANES.lock().unwrap().iter().skip(n).cloned().collect();
    let _t: Vec<Ticket> = v
        .into_iter()
        .filter_map(|l| {
            {
                let mut b = l.busy.lock().unwrap();
                if *b {
                    return None;
                }
                *b = true;
            }
            *l.job.lock().unwrap() = Some(Box::new(|| {}));
            l.cv.notify_one();
            Some(Ticket(l))
        })
        .collect();
}

pub struct Ticket(Arc<Lane>);

impl Ticket {
    pub fn wait(&self) {
        let mut b = self.0.busy.lock().unwrap();
        while *b {
            b = self.0.done.wait(b).unwrap();
        }
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        self.wait();
    }
}

pub unsafe fn run<'a, F: FnOnce() + Send + 'a>(i: usize, f: F) -> Ticket {
    let l = lane(i);
    let b: Box<dyn FnOnce() + Send + 'a> = Box::new(f);
    let b: Job = unsafe { std::mem::transmute::<Box<dyn FnOnce() + Send + 'a>, Job>(b) };
    {
        let mut busy = l.busy.lock().unwrap();
        assert!(!*busy, "pool lane {i} busy");
        *busy = true;
    }
    *l.job.lock().unwrap() = Some(b);
    l.cv.notify_one();
    Ticket(l)
}

pub struct Handle<T>(Ticket, Arc<Mutex<Option<T>>>);

impl<T> Handle<T> {
    pub fn join(self) -> T {
        self.0.wait();
        self.1.lock().unwrap().take().expect("pool job ended without a result")
    }
}

pub fn spawn<T: Send + 'static, F: FnOnce() -> T + Send + 'static>(i: usize, f: F) -> Handle<T> {
    let r = Arc::new(Mutex::new(None));
    let r2 = r.clone();
    Handle(unsafe { run(i, move || *r2.lock().unwrap() = Some(f())) }, r)
}

pub fn plan() -> Vec<usize> {
    #[cfg(target_os = "linux")]
    return bind::plan();
    #[cfg(not(target_os = "linux"))]
    Vec::new()
}

pub fn dom_node(_d: usize) -> usize {
    #[cfg(target_os = "linux")]
    return bind::doms().get(_d).map_or(0, |x| x.node);
    #[cfg(not(target_os = "linux"))]
    0
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub mod topo {
    pub fn list(s: &str) -> Vec<usize> {
        let mut v = Vec::new();
        for part in s.trim().split(',').filter(|x| !x.trim().is_empty()) {
            let mut it = part.split('-').map(|x| x.trim().parse::<usize>().unwrap_or(0));
            let a = it.next().unwrap_or(0);
            let b = it.next().unwrap_or(a);
            v.extend(a..=b);
        }
        v
    }
    pub fn parse(s: &str) -> Vec<(Vec<usize>, usize)> {
        let mut v = Vec::new();
        for (n, node) in s.split(';').enumerate() {
            for l3 in node.split('/') {
                let c = list(l3);
                if !c.is_empty() {
                    v.push((c, n));
                }
            }
        }
        v
    }
    pub fn suggests(nt: usize, sizes: &[usize]) -> bool {
        let big = sizes.iter().copied().max().unwrap_or(0);
        if nt <= 1 || sizes.len() < 2 || big == 0 {
            return false;
        }
        let not_small = sizes.iter().filter(|&&s| s as f64 / big as f64 > 0.6).count();
        nt > big / 2 || nt >= not_small * 4
    }
    pub fn distribute(nt: usize, sizes: &[usize]) -> Vec<usize> {
        let mut occ = vec![0usize; sizes.len()];
        (0..nt)
            .map(|_| {
                let (mut best, mut bf) = (0, f32::MAX);
                for (n, &s) in sizes.iter().enumerate() {
                    let f = (occ[n] + 1) as f32 / s.max(1) as f32;
                    if f < bf {
                        (best, bf) = (n, f);
                    }
                }
                occ[best] += 1;
                best
            })
            .collect()
    }

}

#[cfg(target_os = "linux")]
pub mod bind {
    use super::topo;
    use std::cell::Cell;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    use std::sync::{Mutex, OnceLock};
    pub struct Dom {
        pub cpus: Vec<usize>,
        pub node: usize,
    }
    static GEN: AtomicUsize = AtomicUsize::new(1);
    static PLAN: Mutex<Vec<usize>> = Mutex::new(Vec::new());
    thread_local!(static SEEN: Cell<usize> = const { Cell::new(0) });
    thread_local!(static BOUND: Cell<bool> = const { Cell::new(false) });
    const MW: usize = 64;
    extern "C" {
        fn sched_setaffinity(pid: i32, size: usize, mask: *const u64) -> i32;
        fn sched_getaffinity(pid: i32, size: usize, mask: *mut u64) -> i32;
    }
    fn proc_cpus() -> &'static Vec<usize> {
        static P: OnceLock<Vec<usize>> = OnceLock::new();
        P.get_or_init(|| {
            let mut m = [0u64; MW];
            if unsafe { sched_getaffinity(0, MW * 8, m.as_mut_ptr()) } != 0 {
                return Vec::new();
            }
            (0..MW * 64).filter(|&c| m[c / 64] >> (c % 64) & 1 == 1).collect()
        })
    }
    fn read(p: &str) -> Option<String> { std::fs::read_to_string(p).ok() }
    pub fn doms() -> &'static Vec<Dom> {
        static D: OnceLock<Vec<Dom>> = OnceLock::new();
        D.get_or_init(|| {
            let allowed = proc_cpus();
            let raw: Vec<(Vec<usize>, usize)> = match std::env::var("CYF_TOPO") {
                Ok(t) => topo::parse(&t),
                Err(_) => {
                    let mut nodes = Vec::new();
                    for k in 0..1024 {
                        match read(&format!("/sys/devices/system/node/node{k}/cpulist")) {
                            Some(s) => nodes.push((topo::list(&s), k)),
                            None if k > 0 && nodes.len() > 0 => break,
                            None => {}
                        }
                    }
                    if nodes.is_empty() {
                        nodes.push((topo::list(&read("/sys/devices/system/cpu/online").unwrap_or_default()), 0));
                    }
                    let mut v: Vec<(Vec<usize>, usize)> = Vec::new();
                    for (cpus, k) in nodes {
                        let mut keys: Vec<String> = Vec::new();
                        let mut sets: Vec<Vec<usize>> = Vec::new();
                        for c in cpus {
                            let key = read(&format!("/sys/devices/system/cpu/cpu{c}/cache/index3/shared_cpu_list"))
                                .map_or_else(|| "node".to_string(), |s| s.trim().to_string());
                            match keys.iter().position(|x| *x == key) {
                                Some(i) => sets[i].push(c),
                                None => {
                                    keys.push(key);
                                    sets.push(vec![c]);
                                }
                            }
                        }
                        v.extend(sets.into_iter().map(|s| (s, k)));
                    }
                    v
                }
            };
            raw.into_iter()
                .map(|(c, node)| Dom { cpus: c.into_iter().filter(|x| allowed.is_empty() || allowed.contains(x)).collect(), node })
                .filter(|d| !d.cpus.is_empty())
                .collect()
        })
    }
    fn mode() -> u8 {
        match std::env::var("CYF_BIND").as_deref() {
            Ok("0") => 0,
            Ok("1") => 1,
            _ => 2,
        }
    }
    pub fn set_threads(n: usize) {
        let d = doms();
        let sizes: Vec<usize> = d.iter().map(|x| x.cpus.len()).collect();
        let m = mode();
        let p = if m == 0 || n <= 1 || d.len() < 2 || (m == 2 && !topo::suggests(n, &sizes)) { Vec::new() } else { topo::distribute(n, &sizes) };
        let mut g = PLAN.lock().unwrap();
        if *g != p {
            *g = p;
            GEN.fetch_add(1, Relaxed);
        }
    }
    pub fn plan() -> Vec<usize> { PLAN.lock().unwrap().clone() }
    pub fn plan_nodes() -> Vec<usize> {
        let d = doms();
        let mut v: Vec<usize> = PLAN.lock().unwrap().iter().map(|&k| d[k].node).collect();
        v.sort_unstable();
        v.dedup();
        v
    }
    pub fn on_job(i: usize) {
        let g = GEN.load(Relaxed);
        if SEEN.with(|c| c.replace(g)) == g {
            return;
        }
        let k = PLAN.lock().unwrap().get(i).copied();
        let cpus: &[usize] = match k {
            Some(k) => &doms()[k].cpus,
            None if BOUND.with(|b| b.get()) => proc_cpus(),
            None => return,
        };
        if cpus.is_empty() {
            return;
        }
        let mut mask = [0u64; MW];
        for &c in cpus.iter().filter(|&&c| c < MW * 64) {
            mask[c / 64] |= 1u64 << (c % 64);
        }
        let r = unsafe { sched_setaffinity(0, MW * 8, mask.as_ptr()) };
        BOUND.with(|b| b.set(k.is_some()));
    }
}

#[cfg(windows)]
pub mod l3pin {
    use std::cell::Cell;
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    use std::sync::Mutex;
    type H = *mut c_void;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> H;
        fn GetCurrentThread() -> H;
        fn GetProcessAffinityMask(p: H, pm: *mut usize, sm: *mut usize) -> i32;
        fn SetThreadAffinityMask(t: H, m: usize) -> usize;
        fn GetActiveProcessorGroupCount() -> u16;
        fn GetLogicalProcessorInformationEx(rel: u32, buf: *mut u8, len: *mut u32) -> i32;
        fn VirtualAlloc(addr: *mut c_void, size: usize, ty: u32, protect: u32) -> *mut c_void;
        fn VirtualFree(addr: *mut c_void, size: usize, ty: u32) -> i32;
        fn CreateMutexA(attr: *mut c_void, own: i32, name: *const u8) -> H;
        fn WaitForSingleObject(h: H, ms: u32) -> u32;
        fn ReleaseMutex(h: H) -> i32;
        fn CloseHandle(h: H) -> i32;
        fn Sleep(ms: u32);
    }
    static REQ: AtomicUsize = AtomicUsize::new(0);
    static GEN: AtomicUsize = AtomicUsize::new(1);
    static LAST: Mutex<(usize, usize)> = Mutex::new((0, 0));
    static SEEN_P: Mutex<(Vec<(usize, usize, usize)>, usize)> = Mutex::new((Vec::new(), 0));
    thread_local!(static SEEN: Cell<usize> = const { Cell::new(0) });
    thread_local!(static SLOT: Cell<usize> = const { Cell::new(0) });
    thread_local!(static PINNED: Cell<bool> = const { Cell::new(false) });

    fn env() -> u8 {
        match std::env::var("CYF_L3PIN").ok().and_then(|s| s.bytes().next()) {
            Some(b'0') => 0,
            Some(b'1') => 1,
            _ => 2,
        }
    }
    fn masks() -> Option<(usize, usize)> {
        let (mut pm, mut sm) = (0usize, 0usize);
        (unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut pm, &mut sm) } != 0).then_some((pm, sm))
    }
    fn rd<T: Copy>(b: &[u8], o: usize) -> T { unsafe { std::ptr::read_unaligned(b.as_ptr().add(o) as *const T) } }

    fn decide(pm: usize, sm: usize) -> (usize, usize) {
        let e = env();
        if e == 0 || pm == 0 || pm != sm || unsafe { GetActiveProcessorGroupCount() } != 1 {
            return (0, 0);
        }
        const ALL: u32 = 0xffff;
        let mut n = 0u32;
        unsafe { GetLogicalProcessorInformationEx(ALL, std::ptr::null_mut(), &mut n) };
        let mut b = vec![0u8; n as usize];
        if n == 0 || unsafe { GetLogicalProcessorInformationEx(ALL, b.as_mut_ptr(), &mut n) } == 0 {
            return (0, 0);
        }
        let (mut dom, mut core) = (Vec::new(), Vec::new());
        let mut q = 0usize;
        while q + 8 <= n as usize {
            let rel: u32 = rd(&b, q);
            let sz: u32 = rd(&b, q + 4);
            if sz == 0 {
                break;
            }
            if rel == 2 && rd::<u8>(&b, q + 8) == 3 {
                let m: usize = rd(&b, q + 40);
                if m & pm != 0 {
                    dom.push(m & pm);
                }
            }
            if rel == 0 {
                core.push(rd::<usize>(&b, q + 32));
            }
            q += sz as usize;
        }
        if dom.len() < 2 {
            return (0, 0);
        }
        let l: usize = 40 << 14;
        let ln = unsafe { VirtualAlloc(std::ptr::null_mut(), l * 64, 0x3000, 0x04) } as *mut u32;
        if ln.is_null() {
            return (0, 0);
        }
        let mut perm: Vec<u32> = (0..l as u32).collect();
        let mut r: u64 = 0x9E3779B97F4A7C15;
        for u in (1..l).rev() {
            r ^= r << 13;
            r ^= r >> 7;
            r ^= r << 17;
            perm.swap(u, (r % u as u64) as usize);
        }
        for u in 0..l {
            unsafe { *ln.add(perm[u] as usize * 16) = perm[(u + 1) % l] };
        }
        drop(perm);
        let mut nsd = vec![1e300f64; dom.len()];
        let mut k: u32 = 0;
        for _rep in 0..2 {
            for d in 0..dom.len() {
                if unsafe { SetThreadAffinityMask(GetCurrentThread(), dom[d]) } == 0 {
                    continue;
                }
                unsafe { Sleep(1) };
                for _ in 0..l {
                    k = unsafe { std::ptr::read_volatile(ln.add(k as usize * 16)) };
                }
                let t0 = std::time::Instant::now();
                for _ in 0..l {
                    k = unsafe { std::ptr::read_volatile(ln.add(k as usize * 16)) };
                }
                let ns = t0.elapsed().as_nanos() as f64 / l as f64 + (std::hint::black_box(k) == u32::MAX) as u32 as f64;
                nsd[d] = nsd[d].min(ns);
            }
        }
        let (mut best, mut worst, mut bm) = (1e300f64, 0f64, 0usize);
        for d in 0..dom.len() {
            if nsd[d] >= 1e299 {
                continue;
            }
            if nsd[d] < best {
                best = nsd[d];
                bm = dom[d];
            }
            worst = worst.max(nsd[d]);
        }
        unsafe {
            SetThreadAffinityMask(GetCurrentThread(), pm);
            VirtualFree(ln as *mut c_void, 0, 0x8000);
        }
        let slots = core.iter().filter(|&&c| c & bm != 0).count();
        if bm == 0 || (e != 1 && worst < best * 1.3) {
            println!("info string L3PIN off ({} v {} ns per line)", best as i64, worst as i64);
            return (0, slots);
        }
        println!("info string L3PIN cpus 0x{:x} ({} v {} ns per line, {} cores)", bm, best as i64, worst as i64, slots);
        (bm, slots)
    }
    fn cached(pm: usize, sm: usize) -> (usize, usize) {
        let mut g = SEEN_P.lock().unwrap();
        if let Some(x) = g.0.iter().find(|x| x.0 == pm) {
            return (x.1, x.2);
        }
        let (m, s) = decide(pm, sm);
        let j = g.1 % 4;
        g.1 += 1;
        if g.0.len() < 4 {
            g.0.push((pm, m, s));
        } else {
            g.0[j] = (pm, m, s);
        }
        (m, s)
    }
    pub fn slots() -> usize {
        if env() == 0 {
            return 0;
        }
        match masks() {
            Some((pm, sm)) => match cached(pm, sm) {
                (0, _) => 0,
                (_, s) => s,
            },
            None => 0,
        }
    }
    pub fn set_threads(n: usize) -> bool {
        let pm = masks().map_or(0, |m| m.0);
        let _ = slots();
        REQ.store(n, Relaxed);
        let mut g = LAST.lock().unwrap();
        if *g == (n, pm) {
            return false;
        }
        *g = (n, pm);
        GEN.fetch_add(1, Relaxed);
        true
    }
    fn drop_slot() {
        let h = SLOT.with(|c| c.replace(0));
        if h != 0 {
            unsafe {
                ReleaseMutex(h as H);
                CloseHandle(h as H);
            }
        }
    }
    pub fn on_job(i: usize) {
        let g = GEN.load(Relaxed);
        if SEEN.with(|c| c.replace(g)) == g {
            return;
        }
        drop_slot();
        let Some((pm, sm)) = masks() else { return };
        if PINNED.with(|p| p.replace(false)) {
            unsafe { SetThreadAffinityMask(GetCurrentThread(), pm) };
        }
        let req = REQ.load(Relaxed);
        if req == 0 || i >= req {
            return;
        }
        let (mask, slots) = cached(pm, sm);
        if mask == 0 || req > slots {
            return;
        }
        for k in 0..slots {
            let nm = format!("Local\\cyf_l3pin_{k}\0");
            let h = unsafe { CreateMutexA(std::ptr::null_mut(), 0, nm.as_ptr()) };
            if h.is_null() {
                return;
            }
            let w = unsafe { WaitForSingleObject(h, 0) };
            if w == 0 || w == 0x80 {
                if unsafe { SetThreadAffinityMask(GetCurrentThread(), mask) } != 0 {
                    SLOT.with(|c| c.set(h as usize));
                    PINNED.with(|p| p.set(true));
                    println!("info string L3PIN thread on slot {k}");
                } else {
                    unsafe {
                        ReleaseMutex(h);
                        CloseHandle(h);
                    }
                }
                return;
            }
            unsafe { CloseHandle(h) };
        }
    }
}
