//! Test262 host for trusted conformance scripts. Each worker constructs
//! and drops its own interpreter on its own thread. Only text, shared
//! backing blocks and cancellation signals can cross a thread boundary.
use super::*;
use builtin::arg;
use std::cell::OnceCell;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread::{self, JoinHandle};
use views::Broadcast;

const QUANTUM: Duration = Duration::from_millis(2);

struct Worker {
    sender: SyncSender<Broadcast>,
    cancel: Cancellation,
    handle: JoinHandle<Result<(), String>>,
}

enum Report {
    Text(Vec<u16>),
    Error(String),
}

enum Role {
    Coordinator {
        workers: Vec<Worker>,
        reports: Receiver<Report>,
        failure: Rc<OnceCell<String>>,
    },
    Worker {
        inbox: Receiver<Broadcast>,
        leaving: bool,
    },
}
pub(super) struct Host {
    origin: Instant,
    out: SyncSender<Report>,
    role: Role,
    timers: Vec<(Instant, V)>,
}
impl Trace for Host {
    fn trace(&self, visit: &mut dyn FnMut(Key)) {
        for (_, callback) in &self.timers {
            callback.trace(visit);
        }
    }
}
impl Drop for Host {
    fn drop(&mut self) {
        if let Role::Coordinator {
            workers, failure, ..
        } = &mut self.role
        {
            for worker in workers.iter() {
                worker.cancel.cancel();
            }
            for worker in workers.drain(..) {
                drop(worker.sender);
                let error = match worker.handle.join() {
                    Ok(Ok(())) => continue,
                    Ok(Err(error)) => error,
                    Err(_) => "Test262 worker panicked".into(),
                };
                let _ = failure.set(error);
            }
        }
    }
}

impl Runtime {
    /// Install the agent API for a Test262 script in a dedicated test thread.
    /// The browser never exposes the API or the host timer.
    /// After realm drop, the returned cell contains the first worker failure,
    /// even if the script never polled the report queue or the queue was full.
    pub fn install_test262_agents(&mut self) -> Result<Rc<OnceCell<String>>, Exception> {
        let failure = Rc::new(OnceCell::new());
        let (out, reports) = mpsc::sync_channel(1024);
        self.install_agent(Host {
            origin: Instant::now(),
            out,
            role: Role::Coordinator {
                workers: vec![],
                reports,
                failure: failure.clone(),
            },
            timers: vec![],
        })
        .map_err(Fault::exception)?;
        Ok(failure)
    }

    fn install_agent(&mut self, host: Host) -> Js<()> {
        if !self.can_block || self.agents.is_some() {
            return Err(Fault::Internal);
        }
        let parent = matches!(host.role, Role::Coordinator { .. });
        let global = self.get(self.global, "$262")?.key()?;
        let agent = self.plain()?;
        self.property(global, "agent".into(), V::Object(agent))?;
        for (id, length, coordinator) in [
            ("Agent.start", 1, Some(true)),
            ("Agent.broadcast", 2, Some(true)),
            ("Agent.getReport", 0, Some(true)),
            ("Agent.receiveBroadcast", 1, Some(false)),
            ("Agent.report", 1, Some(false)),
            ("Agent.leaving", 0, Some(false)),
            ("Agent.sleep", 1, None),
            ("Agent.monotonicNow", 0, None),
            ("Agent.setTimeout", 2, None),
        ] {
            if coordinator.is_some_and(|flag| flag != parent) {
                continue;
            }
            let name = id.strip_prefix("Agent.").ok_or(Fault::Internal)?;
            let method = self.install_function(id, name, length)?;
            let owner = if name == "setTimeout" {
                self.global
            } else {
                agent
            };
            self.property(owner, name.into(), V::Object(method))?;
        }
        self.agents = Some(Box::new(host));
        Ok(())
    }

    fn agent(&self) -> Js<&Host> {
        self.agents.as_deref().ok_or(Fault::Internal)
    }
    fn agent_mut(&mut self) -> Js<&mut Host> {
        self.agents.as_deref_mut().ok_or(Fault::Internal)
    }

    fn start_worker(&mut self, source: String) -> Js<()> {
        let host = self.agent()?;
        let Role::Coordinator { workers, .. } = &host.role else {
            return Err(Fault::Internal);
        };
        if workers.len() >= 16 {
            return Err(Fault::Limit("test workers"));
        }
        let (sender, inbox) = mpsc::sync_channel(16);
        let out = host.out.clone();
        let origin = host.origin;
        let cancel = Cancellation::default();
        let token = cancel.clone();
        let limits = self.limits;
        let handle = thread::Builder::new()
            .name("boacam-test262".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let child = Host {
                    origin,
                    out: out.clone(),
                    role: Role::Worker {
                        inbox,
                        leaving: false,
                    },
                    timers: vec![],
                };
                let run = || {
                    let mut runtime = Runtime::test262_worker(limits)?;
                    runtime.cancellation = token.clone();
                    runtime.install_test262_realms()?;
                    runtime.install_agent(child).map_err(Fault::exception)?;
                    let monitor = runtime.monitor();
                    runtime.into_realm().evaluate_script(&source)?;
                    if monitor.stats().unhandled_rejections > 0 {
                        return Err(Exception::new(
                            ExceptionKind::Thrown,
                            "Unhandled worker rejection",
                        ));
                    }
                    Ok::<_, Exception>(())
                };
                if let Err(error) = run() {
                    if token.cancelled()
                        && (error == Fault::Limit("cancelled").exception()
                            || error == Fault::Limit("test agent shutdown").exception())
                    {
                        return Ok(());
                    }
                    let message = format!("{error:?}");
                    let _ = out.try_send(Report::Error(message.clone()));
                    return Err(message);
                }
                Ok(())
            })
            .map_err(|_| Fault::Limit("worker thread"))?;
        let Role::Coordinator { workers, .. } = &mut self.agent_mut()?.role else {
            return Err(Fault::Internal);
        };
        workers.push(Worker {
            sender,
            cancel,
            handle,
        });
        Ok(())
    }

    pub(super) fn agent_call(&mut self, method: &str, args: &[V]) -> Js<V> {
        let first = arg(args, 0);
        match method {
            "monotonicNow" => {
                return Ok(V::Number(
                    self.agent()?.origin.elapsed().as_secs_f64() * 1000.,
                ));
            }
            "sleep" | "setTimeout" => {
                let delay = arg(args, usize::from(method == "setTimeout"));
                let ms = self.primitive(delay, "number")?.number()?.max(0.);
                let wait = Duration::try_from_secs_f64(ms / 1000.)
                    .map_err(|_| Fault::Limit("test timer"))?;
                let deadline = Instant::now()
                    .checked_add(wait)
                    .ok_or(Fault::Limit("test timer"))?;
                if method == "setTimeout" {
                    self.charge_slot("")?;
                    self.agent_mut()?.timers.push((deadline, first));
                } else {
                    while Instant::now() < deadline {
                        self.interrupt()?;
                        thread::sleep(
                            QUANTUM.min(deadline.saturating_duration_since(Instant::now())),
                        );
                    }
                }
            }
            "start" => {
                let source = String::from_utf16(&self.units(first)?)
                    .map_err(|_| Fault::Native(NativeError::Syntax, "Invalid worker source"))?;
                self.start_worker(source)?;
            }
            "broadcast" => {
                let message = self.export_shared(first.key()?)?;
                let Role::Coordinator { workers, .. } = &self.agent()?.role else {
                    return Err(Fault::Internal);
                };
                for worker in workers {
                    worker
                        .sender
                        .try_send(message.clone())
                        .map_err(|_| Fault::Limit("test broadcast"))?;
                }
            }
            "receiveBroadcast" => {
                let Role::Worker { inbox, .. } = &self.agent()?.role else {
                    return Err(Fault::Internal);
                };
                let message = loop {
                    self.interrupt()?;
                    match inbox.recv_timeout(QUANTUM) {
                        Ok(message) => break message,
                        Err(mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(_) => return Err(Fault::Limit("test agent shutdown")),
                    }
                };
                let shared = self.import_shared(message)?;
                self.invoke(first, V::Undefined, &[shared, V::Number(0.)], false)?;
            }
            "report" => {
                let text = self.units(first)?;
                self.charge_text(text.len())?;
                self.agent()?
                    .out
                    .try_send(Report::Text(text.to_vec()))
                    .map_err(|_| Fault::Limit("worker reports"))?;
            }
            "getReport" => {
                let Role::Coordinator { reports, .. } = &self.agent()?.role else {
                    return Err(Fault::Internal);
                };
                return match reports.try_recv() {
                    Ok(Report::Text(text)) => self.copied(&text),
                    Ok(Report::Error(error)) => {
                        eprintln!("Test262 worker failed: {error}");
                        Err(Fault::Internal)
                    }
                    Err(_) => Ok(V::Null),
                };
            }
            "leaving" => {
                let Role::Worker { leaving, .. } = &mut self.agent_mut()?.role else {
                    return Err(Fault::Internal);
                };
                *leaving = true;
            }
            _ => return Err(Fault::Internal),
        }
        Ok(V::Undefined)
    }

    pub(super) fn run_agent_tasks(&mut self, first_error: &mut Option<Exception>) -> Js<()> {
        while let Some(host) = self.agents.as_deref() {
            if matches!(host.role, Role::Worker { leaving: true, .. }) {
                break;
            }
            if host.timers.is_empty() && !self.jobs.waiting() {
                break;
            }
            self.interrupt()?;
            let due = host
                .timers
                .iter()
                .enumerate()
                .min_by_key(|(_, t)| t.0)
                .filter(|(_, t)| t.0 <= Instant::now())
                .map(|(i, _)| i);
            if let Some(index) = due {
                let (_, callback) = self.agent_mut()?.timers.remove(index);
                self.invoke(callback, V::Undefined, &[], false)?;
                self.temporary.clear();
            } else {
                thread::sleep(QUANTUM);
            }
            self.drain_jobs(first_error)?;
        }
        Ok(())
    }
}

#[test]
fn unpolled_worker_failure_survives_teardown() {
    let mut rt = Runtime::test262_worker(Limits::default()).unwrap();
    rt.install_test262_realms().unwrap();
    let failure = rt.install_test262_agents().unwrap();
    rt.start_worker("throw 'late failure'".into()).unwrap();
    let Role::Coordinator { workers, .. } = &rt.agent().unwrap().role else {
        unreachable!()
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    while !workers[0].handle.is_finished() {
        assert!(Instant::now() < deadline);
        thread::sleep(QUANTUM);
    }
    drop(rt);
    assert!(failure.get().unwrap().contains("late failure"));
}
