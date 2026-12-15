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
        (Limits { roots: 0, ..base }, "({})"),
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
    assert!(matches!(rt.run("1", &mut || started += 1), Run::Ran(Ok(_))));
    assert!(
        matches!(rt.run("while(true){}",&mut||started+=1),Run::Ran(Err(e)) if e.kind()==ExceptionKind::Limit)
    );
    assert!(
        matches!(rt.run("1",&mut||started+=1),Run::Refused(e) if e.kind()==ExceptionKind::Limit)
    );
    assert_eq!(started, 2);
    assert_eq!(monitor.stats().steps, 32);
}
