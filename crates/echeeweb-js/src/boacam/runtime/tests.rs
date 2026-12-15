use super::*;
use ScriptValue::{Boolean, Number, Undefined};

fn runtime(stress_gc: bool) -> Runtime {
    Runtime::new(Limits {
        stress_gc,
        ..Limits::default()
    })
    .unwrap()
}

#[test]
fn classic_scripts_match_expected_results_and_boa() {
    let cases = [
        ("while(true){42;break}", Number(42.)),
        ("label:{42;break label;}", Number(42.)),
        ("let i=0;while(i++<1){42;continue}", Number(42.)),
        ("let i=0;a:b:while(i++<1){continue a} i", Number(2.)),
        ("let n=null;n?.x.y", Undefined),
        ("let n=null,i=0;n?.x(i++);i", Number(0.)),
        ("let n=null;n?.().x", Undefined),
        ("try{(null?.x).y}catch(e){1}", Number(1.)),
        (
            r"let o={['\\uD800']:3,['\uD800']:1};o['\\uD800']",
            Number(3.),
        ),
        ("delete 'x'.length", Boolean(false)),
        ("'use strict';try{delete 'x'.length}catch(e){1}", Number(1.)),
        ("delete this.missing", Boolean(true)),
        (
            "this.x=1;delete this.x && typeof x==='undefined'",
            Boolean(true),
        ),
        ("var x=1;delete this.x", Boolean(false)),
        ("var e=0;try{throw 1}catch(e){var e=2;}e", Number(0.)),
        (
            "let get;for(let i=(get=()=>i,0);i<1;){i=1}get()",
            Number(0.),
        ),
        (
            "(function f(){ f = 0; return typeof f; })()",
            ScriptValue::String("function".into()),
        ),
        (
            "(function f(){'use strict';try{f=0}catch(e){return 1}})()",
            Number(1.),
        ),
        (r"let n=+'\u0085';n!==n", Boolean(true)),
        (r"+'\ufeff42\ufeff'", Number(42.)),
        ("({f(){return 3}}).f()", Number(3.)),
        (
            "var x=5; let y=4; this.x===5 && this.y===undefined",
            Boolean(true),
        ),
        ("this.answer=42; answer", Number(42.)),
        ("this===globalThis && this===(()=>this)()", Boolean(true)),
        (
            "function f(){'use strict';return this} f()===undefined && this.f()===this",
            Boolean(true),
        ),
        ("function f(){return this} f()===globalThis", Boolean(true)),
        ("1 + 2 * 3", Number(7.)),
        ("1 / -0", Number(f64::NEG_INFINITY)),
        ("NaN !== NaN && null == undefined", Boolean(true)),
        ("'😀'.length", Number(2.)),
        (r"'\uD800' !== '\uFFFD'", Boolean(true)),
        ("let x=2; `a${x+1}z`", ScriptValue::String("a3z".into())),
        ("1; ;", Number(1.)),
        ("function f(){return\n 42} f()", Undefined),
        (
            "let a=0; false && a++; true || a++; 0 ?? a++; a",
            Number(0.),
        ),
        ("typeof absent", ScriptValue::String("undefined".into())),
        ("let x=3; {let x=4; x++} x", Number(3.)),
        ("function f(){return x; if(false){var x=1}} f()", Undefined),
        (
            "let n=fac(5); function fac(x){return x<2?1:x*fac(x-1)} n",
            Number(120.),
        ),
        ("let f=x=>y=>x+y; f(3)(4)", Number(7.)),
        (
            "function count(){let i=0;return ()=>++i} let c=count(); c()+c()",
            Number(3.),
        ),
        (
            "let a={x:7,f:function(){return ()=>this.x}}; a.f()()",
            Number(7.),
        ),
        ("let a={}; a.self=a; a.self===a", Boolean(true)),
        ("let a=[1,2]; a[0]+=a[1]; a[0]", Number(3.)),
        ("let i=0; do {i++} while(i<2); while(i<4)i++; i", Number(4.)),
        (
            "let s=0;for(let i=0;i<8;i++){if(i===2)continue;if(i===4)break;s+=i} s",
            Number(4.),
        ),
        (
            "let f;for(let i=0;i<3;i++){if(i===1)f=()=>i;} f()",
            Number(1.),
        ),
        ("let a={};try{throw a}catch(e){e===a}", Boolean(true)),
        (
            "function f(){try{return {x:2}}finally{let z={}}} f().x",
            Number(2.),
        ),
        (
            "function f(){try{throw 0}finally{return 4}} f()",
            Number(4.),
        ),
        (
            "let x=0;try{x=1;throw 2}catch(e){x+=e}finally{x++} x",
            Number(4.),
        ),
        ("try{let x=x}catch(e){42}", Number(42.)),
        ("try{const x=0;x=1}catch(e){42}", Number(42.)),
    ];
    let mut failures = Vec::new();
    for (source, expected) in cases {
        for (mode, mut realm) in [
            (
                "Boa",
                Realm::boa(Rc::new(crate::tests::EmptyDocument)).unwrap(),
            ),
            ("normal", runtime(false).into_realm()),
            ("stress", runtime(true).into_realm()),
        ] {
            let actual = realm.evaluate_script(source);
            if actual.as_ref().ok() != Some(&expected) {
                failures.push(format!(
                    "{mode} {source} expected {expected:?}, got {actual:?}"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn callbacks_preserve_arguments_and_captured_environments() {
    for stress in [false, true] {
        let mut rt = runtime(stress);
        rt.register("keep", |cb| {
            assert_eq!(cb.argument(0), Some(ScriptValue::Object));
            cb.collect();
            Response::Argument(0)
        })
        .unwrap();
        rt.register("fail", |cb| {
            cb.collect();
            Response::Throw(0)
        })
        .unwrap();
        let mut r = rt.into_realm();
        r.evaluate_script("let f=keep((x=>()=>++x)(3));").unwrap();
        assert_eq!(r.evaluate_script("keep(f)()").unwrap(), Number(4.));
        assert_eq!(
            r.evaluate_script("try{fail(f)}catch(e){e()}").unwrap(),
            Number(5.)
        );
        assert_eq!(r.evaluate_script("keep({x:42}).x").unwrap(), Number(42.));
    }
}

#[test]
fn handles_keep_cycles_alive_until_release() {
    for stress in [false, true] {
        let rt = runtime(stress);
        let monitor = rt.monitor();
        let mut r = rt.into_realm();
        let a = r.evaluate_rooted("let x={};x.self=x;x").unwrap();
        let b = r.evaluate_rooted("x").unwrap();
        r.evaluate_script("x=null").unwrap();
        assert!(r.same_object(&a, &b).unwrap());
        assert!(runtime(stress).into_realm().inspect(&a).is_err());
        drop(a);
        r.evaluate_script("0").unwrap();
        assert_eq!(r.rooted_count(), 1);
        assert_eq!(r.inspect(&b).unwrap(), ScriptValue::Object);
        let live = monitor.stats().live_cells;
        drop(b);
        r.evaluate_script("0").unwrap();
        assert_eq!(r.rooted_count(), 0);
        assert_eq!(monitor.stats().live_cells, live - 1);
    }
}

#[test]
fn cancellation_is_sticky_and_cannot_be_caught() {
    let mut rt = runtime(true);
    let token = rt.cancellation();
    rt.register("stop", move |cb| {
        assert!(!cb.cancelled());
        token.cancel();
        assert!(cb.cancelled());
        Response::Primitive(Undefined)
    })
    .unwrap();
    let mut r = rt.into_realm();
    for source in ["try{stop()}catch(e){1}finally{2}", "1"] {
        assert_eq!(
            r.evaluate_script(source).unwrap_err().kind(),
            ExceptionKind::Limit
        );
    }
    assert_eq!(
        runtime(false).into_realm().evaluate_script("1").unwrap(),
        Number(1.)
    );
}

#[test]
fn resource_limits_are_host_errors() {
    let base = Limits::default();
    for (limits, source) in [
        (
            Limits {
                timeout: Duration::ZERO,
                ..base
            },
            "0",
        ),
        (
            Limits {
                instructions: 15,
                ..base
            },
            "try{while(true){}}catch(e){0}",
        ),
        (Limits { calls: 3, ..base }, "function f(){return f()} f()"),
        (Limits { frames: 2, ..base }, "1+(2*3)"),
        (
            Limits {
                loop_iterations: 2,
                ..base
            },
            "for(;;){}",
        ),
        (
            Limits {
                live_cells: 2,
                ..base
            },
            "({})",
        ),
        (Limits { entries: 4, ..base }, "let x"),
        (
            Limits {
                operands: 1,
                ..base
            },
            "1+2",
        ),
        (
            Limits {
                text_units: 34,
                ..base
            },
            "'abc'",
        ),
    ] {
        let mut r = Runtime::new(limits).unwrap().into_realm();
        assert_eq!(
            r.evaluate_script(source).unwrap_err().kind(),
            ExceptionKind::Limit,
            "{source}"
        );
        assert_eq!(r.rooted_count(), 0);
    }
}

#[test]
fn failures_have_distinct_kinds_and_modules_do_not_execute() {
    let mut r = runtime(true).into_realm();
    assert_eq!(
        r.evaluate_script("let = ;").unwrap_err().kind(),
        ExceptionKind::Syntax
    );
    assert_eq!(
        r.evaluate_script("throw 42").unwrap_err().kind(),
        ExceptionKind::Thrown
    );
    r.evaluate_script("let x=1").unwrap();
    assert_eq!(
        r.evaluate_module("x=2").unwrap_err().kind(),
        ExceptionKind::Unsupported
    );
    assert_eq!(r.evaluate_script("x").unwrap(), Number(1.));
}

#[test]
fn host_cannot_reenter_through_another_realm() {
    let mut outer = runtime(false);
    let inner = Rc::new(std::cell::RefCell::new(runtime(true).into_realm()));
    let nested = inner.clone();
    outer
        .register("nest", move |_| {
            for _ in 0..2 {
                let err = nested
                    .borrow_mut()
                    .evaluate_script("var attempted=true")
                    .unwrap_err();
                assert_eq!(err.kind(), ExceptionKind::Reentrant);
            }
            Response::Primitive(Undefined)
        })
        .unwrap();
    let mut realm = outer.into_realm();
    assert_eq!(
        realm
            .evaluate_script("nest(); throw 42")
            .unwrap_err()
            .kind(),
        ExceptionKind::Thrown
    );
    assert_eq!(
        inner
            .borrow_mut()
            .evaluate_script("typeof attempted==='undefined'")
            .unwrap(),
        Boolean(true)
    );
}

#[test]
fn exhausted_fuel_does_not_reset_between_scripts() {
    let mut rt = Runtime::new(Limits {
        instructions: 32,
        ..Limits::default()
    })
    .unwrap();
    let monitor = rt.monitor();
    let mut started = 0;
    assert!(matches!(
        rt.run("1", false, &mut || started += 1),
        Run::Ran(Ok(_))
    ));
    assert!(
        matches!(rt.run("while(true){}",false,&mut||started+=1),Run::Ran(Err(e)) if e.kind()==ExceptionKind::Limit)
    );
    assert!(
        matches!(rt.run("1",false,&mut||started+=1),Run::Refused(e) if e.kind()==ExceptionKind::Limit)
    );
    assert_eq!(started, 2);
    assert_eq!(monitor.stats().steps, 32);
}

#[test]
fn setup_failure_does_not_publish_partial_globals() {
    let mut r = Runtime::new(Limits {
        live_cells: 3,
        ..Limits::default()
    })
    .unwrap()
    .into_realm();
    assert_eq!(
        r.evaluate_script("let x=3; function f(){}")
            .unwrap_err()
            .kind(),
        ExceptionKind::Limit
    );
    assert_eq!(r.evaluate_script("let x=2;x").unwrap(), Number(2.));
}

#[test]
fn configurable_globals_and_accessors() {
    let mut r = runtime(true).into_realm();
    r.evaluate_script("globalThis.x=1").unwrap();
    assert_eq!(r.evaluate_script("let x=2; x+this.x").unwrap(), Number(3.));
    for s in ["({get x(){return 1}}).x", "({set x(v){}})"] {
        assert_eq!(
            r.evaluate_script(s).unwrap_err().kind(),
            ExceptionKind::Unsupported
        );
    }
}

#[test]
fn heap_and_binding_limits_allow_nonallocating_loops() {
    let rt = Runtime::new(Limits {
        live_cells: 4,
        ..Limits::default()
    })
    .unwrap();
    let m = rt.monitor();
    let mut r = rt.into_realm();
    r.evaluate_script("function f(){}").unwrap();
    let before = m.stats().collections;
    r.evaluate_script("var i=0;while(i<100)i++").unwrap();
    assert!(m.stats().collections - before <= 2);
    let mut r = Runtime::new(Limits {
        entries: 6,
        ..Limits::default()
    })
    .unwrap()
    .into_realm();
    assert_eq!(
        r.evaluate_script("let i=0;for(const x=0;i<1;i++){} i")
            .unwrap(),
        Number(1.)
    );
}

#[test]
fn register_charges_once_and_failure_is_atomic() {
    let base = runtime(false).monitor().stats();
    let mut rt = Runtime::new(Limits {
        text_units: base.text_units + 1,
        live_cells: 3,
        ..Limits::default()
    })
    .unwrap();
    assert!(
        rt.register("xx", |_| Response::Primitive(Undefined))
            .is_err()
    );
    rt.register("x", |_| Response::Primitive(Undefined))
        .unwrap();
    assert_eq!(rt.monitor().stats().text_units, base.text_units + 1);
    let mut rt = Runtime::new(Limits {
        entries: base.entries,
        ..Limits::default()
    })
    .unwrap();
    assert!(
        rt.register("x", |_| Response::Primitive(Undefined))
            .is_err()
    );
    assert_eq!(rt.heap.len(), base.live_cells);
    assert_eq!(rt.stats.text_units, base.text_units);
}

#[test]
fn snapshots_never_need_a_root_slot() {
    let mut r = Runtime::new(Limits {
        roots: 0,
        ..Limits::default()
    })
    .unwrap()
    .into_realm();
    assert_eq!(
        r.evaluate_script("let x=1;({})").unwrap(),
        ScriptValue::Object
    );
    assert!(matches!(r.evaluate_rooted("x=2;({})"),Err(e) if e.kind()==ExceptionKind::Limit));
    assert_eq!(r.evaluate_script("x").unwrap(), Number(1.));
}

// The current Boa fork disagrees with V8 on these two cases.
#[test]
fn lexical_header_tdz_and_exact_rounding() {
    for stress in [false, true] {
        for (source, expected) in [
            (
                "let j=7;try{for(let i=j,j=1;false;){} }catch(e){42}",
                Number(42.),
            ),
            (
                "+'0x200000000000010' === +'0x200000000000011'",
                Boolean(false),
            ),
        ] {
            assert_eq!(
                runtime(stress)
                    .into_realm()
                    .evaluate_script(source)
                    .unwrap(),
                expected,
                "{source}"
            );
        }
    }
}

#[test]
fn boacam_callback_cannot_start_boa() {
    let mut rt = runtime(false);
    let mut other = Realm::boa(Rc::new(crate::tests::EmptyDocument)).unwrap();
    rt.register("nested", move |_| {
        assert_eq!(
            other.evaluate_script("1").unwrap_err().kind(),
            ExceptionKind::Reentrant
        );
        Response::Primitive(Undefined)
    })
    .unwrap();
    rt.into_realm().evaluate_script("nested()").unwrap();
}

#[test]
fn full_heap_retries_collection_before_allocation() {
    let mut r = Runtime::new(Limits {
        live_cells: 3,
        ..Limits::default()
    })
    .unwrap()
    .into_realm();
    let a = r.evaluate_rooted("({})").unwrap();
    drop(a);
    assert_eq!(
        r.evaluate_script("let o={};o=null;({x:1}).x").unwrap(),
        Number(1.)
    );
}

#[test]
fn abrupt_statements_supply_undefined() {
    for stress in [false, true] {
        for s in [
            "while(true){42;try{break;}finally{}}",
            "while(true){42;if(true)break;}",
            "while(true){42;try{throw 0}catch{break}}",
            "while(true){42;try{}finally{break}}",
        ] {
            assert_eq!(
                runtime(stress).into_realm().evaluate_script(s).unwrap(),
                Undefined,
                "{s}"
            );
        }
    }
}

#[test]
fn quotas_only_charge_committed_declarations() {
    let rt = Runtime::new(Limits {
        entries: 5,
        ..Limits::default()
    })
    .unwrap();
    let m = rt.monitor();
    let mut r = rt.into_realm();
    assert_eq!(
        r.evaluate_script("var a,b;").unwrap_err().kind(),
        ExceptionKind::Limit
    );
    assert_eq!(m.stats().entries, 4);
    r.evaluate_script("var c;").unwrap();
    let mut rt = runtime(false);
    rt.limits.text_units = rt.stats.text_units + 1;
    rt.limits.entries = rt.stats.entries + 1;
    let key = rt.alloc(Cell::Object(HashMap::new())).unwrap();
    assert!(rt.property(key, "xx".into(), V::Null).is_err());
    assert!(
        rt.define(rt.global, "xx".into(), V::Null, true, false)
            .is_err()
    );
    rt.property(key, "x".into(), V::Null).unwrap();
}

#[test]
fn later_function_declaration_wins_with_room_for_one() {
    let mut r = Runtime::new(Limits {
        live_cells: 4,
        ..Limits::default()
    })
    .unwrap()
    .into_realm();
    assert_eq!(
        r.evaluate_script("function f(){} function f(){} typeof f")
            .unwrap(),
        ScriptValue::String("function".into())
    );
    assert_eq!(
        runtime(true)
            .into_realm()
            .evaluate_script("function f(){return 1}function f(){return 2}f()")
            .unwrap(),
        Number(2.)
    );
}

#[test]
fn global_this_is_configurable_and_writable() {
    for stress in [false, true] {
        for source in [
            "delete this.globalThis",
            "globalThis=1;this.globalThis===1",
            "let globalThis=1;globalThis===1",
            "!delete this.undefined",
        ] {
            assert_eq!(
                runtime(stress)
                    .into_realm()
                    .evaluate_script(source)
                    .unwrap(),
                Boolean(true),
                "{source}"
            );
        }
    }
}
