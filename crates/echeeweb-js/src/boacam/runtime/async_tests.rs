//! Regression tests for promise and async-job behaviour. Each script turn
//! ends with a checkpoint, so jobs queued in one turn are visible in the next.
use super::*;
use ScriptValue::{Boolean, Number};

fn fresh(stress_gc: bool) -> Realm {
    Runtime::new(Limits {
        stress_gc,
        ..Limits::default()
    })
    .unwrap()
    .into_realm()
}

/// Runs `check` on a new realm in normal and stress GC modes.
fn each_mode(check: impl Fn(&mut Realm)) {
    for stress_gc in [false, true] {
        check(&mut fresh(stress_gc));
    }
}

/// Evaluates one script turn and returns its completion value.
fn run(realm: &mut Realm, source: &str) -> ScriptValue {
    realm
        .evaluate_script(source)
        .unwrap_or_else(|e| panic!("{source}: {e:?}"))
}

/// Evaluates one script turn that must produce a string.
fn text(realm: &mut Realm, source: &str) -> String {
    match run(realm, source) {
        ScriptValue::String(s) => s,
        other => panic!("{source}: expected a string, got {other:?}"),
    }
}

#[test]
fn executor_runs_synchronously_and_reactions_wait_for_the_checkpoint() {
    each_mode(|r| {
        let same_turn = text(
            r,
            r#"
            let log = [];
            new Promise(res => { log.push('executor'); res('v') })
                .then(v => log.push(v));
            log.push('after');
            log.join()
            "#,
        );
        assert_eq!(same_turn, "executor,after");
        assert_eq!(text(r, "log.join()"), "executor,after,v");
    });
}

#[test]
fn executor_throws_become_rejections_and_first_settlement_wins() {
    each_mode(|r| {
        run(
            r,
            r#"
            let log = [];
            new Promise(() => { throw 7 }).catch(v => log.push('throw:' + v));
            new Promise((res, rej) => { rej(1); res(2) }).catch(v => log.push('first:' + v));
            new Promise(res => { res(3); throw 4 }).then(v => log.push('fulfil:' + v));
            Promise.resolve().then(() => { throw 5 }).catch(v => log.push('handler:' + v));
            "#,
        );
        assert_eq!(text(r, "log.join()"), "throw:7,first:1,fulfil:3,handler:5");
    });
}

#[test]
fn promise_constructor_rejects_bad_calls_synchronously() {
    each_mode(|r| {
        assert_eq!(
            text(
                r,
                r#"
                let errors = [];
                try { Promise(() => {}) } catch (e) { errors.push(e instanceof TypeError) }
                try { new Promise(1) } catch (e) { errors.push(e instanceof TypeError) }
                errors.join()
                "#,
            ),
            "true,true"
        );
    });
}

#[test]
fn thenable_then_is_read_once_during_resolution_and_called_in_a_job() {
    each_mode(|r| {
        let same_turn = text(
            r,
            r#"
            let log = [], reads = 0;
            let thenable = {
                get then() {
                    reads++;
                    log.push('get');
                    return res => { log.push('call'); res(1) };
                }
            };
            new Promise(res => res(thenable)).then(v => log.push('value:' + v));
            log.push('sync');
            log.join()
            "#,
        );
        assert_eq!(same_turn, "get,sync");
        assert_eq!(
            text(r, "log.join() + '|' + reads"),
            "get,sync,call,value:1|1"
        );
    });
}

#[test]
fn throwing_then_getter_rejects_the_promise_once() {
    each_mode(|r| {
        run(
            r,
            r#"
            let log = [], reads = 0;
            new Promise(res => res({ get then() { reads++; throw 'boom' } }))
                .catch(e => log.push(e));
            "#,
        );
        assert_eq!(text(r, "log.join() + '|' + reads"), "boom|1");
    });
}

#[test]
fn promise_resolve_returns_the_same_promise_only_for_matching_constructors() {
    each_mode(|r| {
        assert_eq!(
            run(
                r,
                r#"
                let p = new Promise(() => {});
                class Sub extends Promise {}
                let s = new Sub(() => {});
                Promise.resolve(p) === p && Promise.resolve(s) !== s && Sub.resolve(s) === s
                "#,
            ),
            Boolean(true)
        );
    });
}

#[test]
fn self_resolution_rejects_with_a_type_error() {
    each_mode(|r| {
        run(
            r,
            r#"
            let log = [];
            let resolveLater;
            let p = new Promise(res => { resolveLater = res });
            resolveLater(p);
            p.catch(e => log.push(e instanceof TypeError));
            let q = Promise.resolve().then(() => q);
            q.catch(e => log.push(e instanceof TypeError));
            "#,
        );
        assert_eq!(text(r, "log.join()"), "true,true");
    });
}

#[test]
fn reactions_run_in_fifo_order_across_chains() {
    each_mode(|r| {
        let same_turn = text(
            r,
            r#"
            let log = [];
            Promise.resolve().then(() => log.push('a1')).then(() => log.push('a2'));
            Promise.resolve().then(() => log.push('b1')).then(() => log.push('b2'));
            log.push('sync');
            log.join()
            "#,
        );
        assert_eq!(same_turn, "sync");
        assert_eq!(text(r, "log.join()"), "sync,a1,b1,a2,b2");
    });
}

#[test]
fn reactions_from_each_turn_run_before_the_next_turn_starts() {
    each_mode(|r| {
        assert_eq!(
            text(
                r,
                "let log = []; let p = Promise.resolve(1); p.then(v => log.push('then' + v)); log.push('same-turn'); log.join()",
            ),
            "same-turn"
        );
        assert_eq!(
            text(r, "log.push('next-turn'); log.join()"),
            "same-turn,then1,next-turn"
        );
        assert_eq!(
            text(
                r,
                "p.then(v => log.push('later' + v)); log.push('same-turn-3'); log.join()",
            ),
            "same-turn,then1,next-turn,same-turn-3"
        );
        assert_eq!(
            text(r, "log.join()"),
            "same-turn,then1,next-turn,same-turn-3,later1"
        );
    });
}

#[test]
fn async_function_suspends_at_await_until_the_checkpoint() {
    each_mode(|r| {
        let same_turn = text(
            r,
            r#"
            let log = [];
            async function f() { log.push('f1'); await null; log.push('f2'); return 'r' }
            f().then(v => log.push(v));
            log.push('sync');
            log.join()
            "#,
        );
        assert_eq!(same_turn, "f1,sync");
        assert_eq!(text(r, "log.join()"), "f1,sync,f2,r");
    });
}

#[test]
fn await_turns_a_rejection_into_an_exception_in_the_async_function() {
    each_mode(|r| {
        run(
            r,
            r#"
            let log = [];
            async function f() {
                try { await Promise.reject('no') } catch (e) { return 'caught:' + e }
            }
            f().then(v => log.push(v));
            "#,
        );
        assert_eq!(text(r, "log.join()"), "caught:no");
    });
}

#[test]
fn await_shares_the_job_queue_with_then_reactions() {
    each_mode(|r| {
        run(
            r,
            r#"
            let log = [];
            async function a() { log.push('a1'); await undefined; log.push('a2') }
            a();
            Promise.resolve().then(() => log.push('p1')).then(() => log.push('p2'));
            log.push('sync');
            "#,
        );
        assert_eq!(text(r, "log.join()"), "a1,sync,a2,p1,p2");
    });
}

#[test]
fn returning_a_promise_from_an_async_function_takes_two_extra_ticks() {
    each_mode(|r| {
        run(
            r,
            r#"
            let log = [];
            async function h() { return Promise.resolve(1) }
            h().then(() => log.push('h'));
            Promise.resolve()
                .then(() => log.push('t1'))
                .then(() => log.push('t2'))
                .then(() => log.push('t3'))
                .then(() => log.push('t4'));
            "#,
        );
        assert_eq!(text(r, "log.join()"), "t1,t2,h,t3,t4");
    });
}

#[test]
fn generator_body_runs_only_up_to_each_yield() {
    each_mode(|r| {
        let same_turn = text(
            r,
            r#"
            let log = [];
            function* g() { log.push('g1'); yield 1; log.push('g2') }
            let it = g();
            log.push('created');
            it.next();
            log.push('after-first-next');
            log.join()
            "#,
        );
        assert_eq!(same_turn, "created,g1,after-first-next");
        assert_eq!(
            text(r, "it.next(); log.join()"),
            "created,g1,after-first-next,g2"
        );
    });
}

#[test]
fn async_generator_suspends_at_yield_until_next_is_called() {
    each_mode(|r| {
        let same_turn = text(
            r,
            r#"
            let log = [];
            async function* ag() { log.push('ag1'); yield 'y'; log.push('ag2') }
            let it = ag();
            it.next().then(v => log.push('next:' + v.value));
            log.push('sync');
            log.join()
            "#,
        );
        assert_eq!(same_turn, "ag1,sync");
        assert_eq!(text(r, "log.join()"), "ag1,sync,next:y");
        assert_eq!(
            text(r, "it.next(); log.push('after-second'); log.join()"),
            "ag1,sync,next:y,ag2,after-second"
        );
    });
}

#[test]
fn combinators_settle_from_their_inputs() {
    each_mode(|r| {
        assert_eq!(
            run(
                r,
                r#"
                let log = [];
                Promise.all([1, Promise.resolve(2)]).then(v => log.push('all:' + v.join()));
                Promise.all([Promise.reject(3), Promise.reject(4)]).catch(e => log.push('all-reject:' + e));
                Promise.allSettled([5, Promise.reject(6)]).then(v => log.push('settled:' + v.map(x => x.status).join()));
                Promise.race([new Promise(() => {}), Promise.resolve(7)]).then(v => log.push('race:' + v));
                Promise.any([Promise.reject(8), Promise.resolve(9)]).then(v => log.push('any:' + v));
                Promise.any([Promise.reject(10)]).catch(e => log.push('aggregate:' + (e instanceof AggregateError) + ':' + e.errors.join()));
                Promise.all([]).then(v => log.push('empty:' + v.length));
                log.length
                "#,
            ),
            Number(0.)
        );
        assert_eq!(
            text(r, "log.sort().join('|')"),
            "aggregate:true:10|all-reject:3|all:1,2|any:9|empty:0|race:7|settled:fulfilled,rejected"
        );
    });
}

#[test]
fn finally_passes_values_through_and_handles_throws() {
    each_mode(|r| {
        run(
            r,
            r#"
            let log = [];
            Promise.resolve(5).finally(() => log.push('f1')).then(v => log.push('value:' + v));
            Promise.resolve(6).finally(() => 9).then(v => log.push('ignored:' + v));
            Promise.resolve(7).finally(() => { throw 'x' }).catch(e => log.push('thrown:' + e));
            Promise.reject(8).finally(() => {}).catch(e => log.push('rejected:' + e));
            Promise.resolve(10).finally(() => Promise.reject(11)).catch(e => log.push('waited:' + e));
            "#,
        );
        assert_eq!(
            text(r, "log.sort().join('|')"),
            "f1|ignored:6|rejected:8|thrown:x|value:5|waited:11"
        );
    });
}

#[test]
fn finally_waits_for_a_promise_returned_by_its_callback() {
    each_mode(|r| {
        run(
            r,
            r#"
            let log = [];
            let slow = Promise.resolve().then(() => log.push('slow-1')).then(() => log.push('slow-2'));
            Promise.resolve(1).finally(() => slow).then(() => log.push('finally-done'));
            "#,
        );
        assert_eq!(text(r, "log.join()"), "slow-1,slow-2,finally-done");
    });
}

#[test]
fn queued_closures_survive_collection_and_release_their_bytecode() {
    for checkpoint in [false, true] {
        let mut rt = Runtime::new(Limits::default()).unwrap();
        let source = "(() => { const f = () => 42; Promise.resolve().then(f); return f })()";
        let Run::Ran(Ok(completion)) = rt.run(source, true, &mut || {}) else {
            panic!()
        };
        let root = completion.root.unwrap();
        let key = rt.roots.get(root).unwrap().key().unwrap();
        let Some(Cell::Function { unit, .. }) = rt.heap.get(key) else {
            panic!()
        };
        let unit = Rc::downgrade(unit);
        assert_eq!(rt.jobs.len(), 1);
        if checkpoint {
            rt.release(root);
            rt.collect(&[]);
            assert!(unit.upgrade().is_some());
            rt.checkpoint().unwrap();
            assert_eq!(rt.jobs.len(), 0);
            rt.collect(&[]);
            assert!(unit.upgrade().is_none());
        } else {
            rt.cancellation().cancel();
            assert!(rt.checkpoint().is_err());
            assert_eq!(rt.rooted_count(), 1);
            assert_eq!(rt.jobs.len(), 1);
        }
        drop(rt);
        assert!(unit.upgrade().is_none());
    }
}

#[test]
fn rejection_report_waits_for_jobs_and_counts_one_late_handler() {
    let rt = Runtime::new(Limits::default()).unwrap();
    let monitor = rt.monitor();
    let mut realm = rt.into_realm();
    run(
        &mut realm,
        "let p = Promise.reject(1); Promise.resolve().then(() => { p.catch(()=>{}) }); let q = Promise.reject(2)",
    );
    assert_eq!(monitor.stats().unhandled_rejections, 1);
    assert_eq!(monitor.stats().handled_late, 0);
    run(&mut realm, "q.catch(()=>{}); q.catch(()=>{})");
    assert_eq!(monitor.stats().unhandled_rejections, 1);
    assert_eq!(monitor.stats().handled_late, 1);
    assert_eq!(monitor.stats().pending_jobs, 0);
}

#[test]
fn realms_share_a_queue_but_independent_agents_do_not() {
    let mut rt = Runtime::new(Limits {
        stress_gc: true,
        ..Limits::default()
    })
    .unwrap();
    rt.install_test262_realms().unwrap();
    let mut other = fresh(true);
    let source = r#"
        let log=[], child=$262.createRealm();
        child.global.log=log;
        Promise.resolve().then(()=>log.push(1));
        child.evalScript("(async () => { await 0; log.push(2) })()");
        Promise.resolve().then(()=>log.push(3));
    "#;
    assert!(matches!(rt.run(source, false, &mut || {}), Run::Ran(Ok(_))));
    assert_eq!(rt.jobs.len(), 3);
    run(&mut other, "Promise.resolve().then(()=>{})");
    assert_eq!(rt.jobs.len(), 3);
    rt.checkpoint().unwrap();
    assert_eq!(text(&mut rt.into_realm(), "log.join()"), "1,2,3");
}

#[test]
fn async_generator_queues_requests_and_catches_rejected_yields() {
    each_mode(|r| {
        run(
            r,
            r#"
        let log = [];
        async function* g() {
            try { yield Promise.reject(2) } catch(e) { yield e }
            try { yield await 3 } finally { log.push('finally') }
        }
        const it = g();
        for (const job of [it.next(), it.next(), it.return(Promise.resolve(4)), it.next(), it.throw(5)]) {
            job.then(r=>log.push(r.value+':'+r.done), e=>log.push('err:'+e));
        }
        "#,
        );
        assert_eq!(
            text(r, "log.join()"),
            "2:false,3:false,finally,4:true,undefined:true,err:5"
        );
    });
}

#[test]
fn async_arrow_retains_lexical_this_and_rejects_parameter_errors() {
    each_mode(|r| {
        run(
            r,
            r#"
            let log=[];
            const receiver = { n: 41, make() {return async x => this.n + await x} };
            receiver.make().call(null, 1).then(v=>log.push(v));
            (async ({x}) => x)(null).catch(e=>log.push(e instanceof TypeError));
        "#,
        );
        assert_eq!(text(r, "log.join()"), "true,42");
    });
}

#[test]
fn for_await_unwraps_sync_values_and_waits_for_close() {
    each_mode(|r| {
        run(
            r,
            r#"
            let log=[];
            async function test() {
                for await (const x of [Promise.resolve(1),2]) { log.push(x) }
                const iter = {
                    [Symbol.asyncIterator]() {return this},
                    next() { return {value:3, done:false} },
                    async return() { await 0; log.push('closed'); return {} }
                };
                for await (const x of iter) { log.push(x); break }
                log.push('end');
            }
            test().catch(e=>log.push(String(e)));
        "#,
        );
        assert_eq!(text(r, "log.join()"), "1,2,3,closed,end");
    });
}

#[test]
fn keyed_methods_are_opt_in_per_agent() {
    assert_eq!(
        run(
            &mut fresh(false),
            "!('allKeyed' in Promise || 'allSettledKeyed' in Promise)"
        ),
        Boolean(true)
    );
    let mut rt = Runtime::with_await_dictionary_proposal(Limits::default()).unwrap();
    rt.install_test262_realms().unwrap();
    let mut r = rt.into_realm();
    run(
        &mut r,
        "let result; $262.createRealm().global.Promise.allKeyed({a:42}).then(o=>result=o.a)",
    );
    assert_eq!(run(&mut r, "result"), Number(42.));
}

#[test]
fn asynchronous_disposal_is_sequential_and_keeps_both_errors() {
    each_mode(|r| {
        run(
            r,
            r#"
            let log = [];
            async function test() {
                await using a = { [Symbol.dispose]() { log.push('sync'); throw 'last' } };
                await using b = { async [Symbol.asyncDispose]() { await 0; log.push('async'); throw 'first' } };
                throw 'body';
            }
            test().catch(e => log.push(e.error, e.suppressed.error, e.suppressed.suppressed));
        "#,
        );
        assert_eq!(text(r, "log.join()"), "async,sync,last,first,body");
    });
}

#[test]
fn async_disposal_precedes_the_next_loop_iteration() {
    each_mode(|r| {
        run(
            r,
            r#"
            let log=[];
            const item = n => ({n, async [Symbol.asyncDispose]() { await null; log.push(-n) }});
            (async () => {
                for (await using x of [item(1),item(2)]) { log.push(x.n); }
                log.push(3);
            })();
        "#,
        );
        assert_eq!(text(r, "log.join()"), "1,-1,2,-2,3");
    });
}

#[test]
fn from_async_closes_an_iterator_after_a_rejected_mapper() {
    each_mode(|r| {
        run(
            r,
            r#"
            let log = [];
            const it = {
                [Symbol.asyncIterator]() { return this },
                next() {return {value: 1}},
                async return() {await 0; log.push('close'); throw 'secondary'}
            };
            Array.fromAsync(it, async () => {throw 'original'}).catch(e=>log.push(e));
        "#,
        );
        assert_eq!(text(r, "log.join()"), "close,original");
    });
}

#[test]
fn atomics_waiters_use_byte_offsets_and_resume_in_notification_order() {
    each_mode(|r| {
        run(
            r,
            r#"
            const b = new SharedArrayBuffer(16);
            const a = new Int32Array(b);
            const v = new BigInt64Array(b,8);
            const log = [];
            Atomics.waitAsync(a,2,0).value.then(x=>log.push('first '+x));
            Atomics.waitAsync(v,0,0n).value.then(x=>log.push('second '+x));
            Atomics.waitAsync(a,0,0).value.then(x=>log.push('other '+x));
            if (Atomics.notify(a,2,0)!==0 || Atomics.notify(v,0,1)!==1) throw 1;
            if (Atomics.notify(a,0)!==1 || Atomics.notify(a,2)!==1) throw 2;
        "#,
        );
        assert_eq!(text(r, "log.join()"), "first ok,other ok,second ok");
        assert_eq!(
            run(
                r,
                "try {Atomics.wait(a,0,1,0)}catch(e){e instanceof TypeError}"
            ),
            Boolean(true)
        );
        assert_eq!(
            run(
                r,
                "typeof $262 === 'undefined' && typeof setTimeout === 'undefined'"
            ),
            Boolean(true)
        );
    });
}

#[test]
fn shared_workers_keep_their_own_heap_and_cancel_on_drop() {
    let mut rt = Runtime::test262_worker(Limits {
        stress_gc: true,
        ..Limits::default()
    })
    .unwrap();
    rt.install_test262_realms().unwrap();
    let failure = rt.install_test262_agents().unwrap();
    let mut r = rt.into_realm();
    assert_eq!(
        text(
            &mut r,
            r#"
        let secret = 42;
        const sab = new SharedArrayBuffer(8);
        const a = new Int32Array(sab);
        $262.agent.start(`
            $262.agent.receiveBroadcast(b=>{
                const x = new Int32Array(b);
                Atomics.add(x,0,1);
                $262.agent.report(typeof secret);
                Atomics.wait(x,1,0);
            });
        `);
        $262.agent.broadcast(sab);
        let report;
        while ((report = $262.agent.getReport()) === null) $262.agent.sleep(1);
        report+':'+Atomics.load(a,0)
    "#
        ),
        "undefined:1"
    );
    // The worker can be inside an infinite wait. Drop must cancel and join it.
    drop(r);
    assert_eq!(failure.get(), None);
}

#[test]
fn weak_targets_survive_all_reactions_in_the_current_turn() {
    for stress_gc in [false, true] {
        let mut rt = Runtime::new(Limits {
            stress_gc,
            ..Limits::default()
        })
        .unwrap();
        rt.register("gc", |cb| {
            cb.collect();
            Response::Primitive(ScriptValue::Undefined)
        })
        .unwrap();
        let mut r = rt.into_realm();
        run(
            &mut r,
            r#"
            const first = new WeakRef({tag:42});
            const log = [];
            let second;
            Promise.resolve().then(() => {
                gc();
                log.push(first.deref()?.tag);
                second = new WeakRef({tag:41});
            }).then(() => {
                gc();
                log.push(second.deref()?.tag);
            });
        "#,
        );
        assert_eq!(text(&mut r, "log.join()"), "42,41");
        assert_eq!(
            run(&mut r, "gc(); !first.deref() && !second.deref()"),
            Boolean(true)
        );
    }
}

#[test]
fn throwing_species_capabilities_report_a_job_error_after_later_jobs_run() {
    each_mode(|realm| {
        let err = realm
            .evaluate_script(
                r#"
            const log = [];
            const p = Promise.resolve(1);
            p.constructor = { [Symbol.species]: function (executor) {
                executor(() => { throw 'resolve failed' }, () => { throw 'reject failed' });
            }};
            p.then(() => log.push('first'));
            p.then(() => { throw 'handler failed' });
            Promise.resolve().then(() => log.push('last'));
        "#,
            )
            .unwrap_err();
        assert_eq!(err.kind(), ExceptionKind::Thrown);
        assert_eq!(err.message(), "resolve failed");
        assert_eq!(text(realm, "log.join()"), "first,last");
        let err = realm
            .evaluate_script("p.then(() => { throw 0 })")
            .unwrap_err();
        assert_eq!(err.message(), "reject failed");
        run(
            realm,
            "Promise.resolve().then(() => { throw 'ordinary rejection' })",
        );
    });
}
