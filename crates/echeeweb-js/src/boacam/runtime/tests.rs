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
        (
            Limits {
                nested_callbacks: 1,
                ..base
            },
            "[1].forEach(function(){})",
        ),
        (Limits { calls: 3, ..base }, "function f(){return f()} f()"),
        (Limits { calls: 3, ..base }, "function f(x=f()){} f()"),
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
    assert_eq!(
        r.evaluate_script("({get x(){return 1}}).x").unwrap(),
        Number(1.)
    );
    assert_eq!(
        r.evaluate_script("let v;let o={set x(n){v=n}}; o.x=5;v")
            .unwrap(),
        Number(5.)
    );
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
    let key = rt.plain().unwrap();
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

fn compare(scripts: &[(&str, ScriptValue)]) {
    let mut errors = Vec::new();
    for (s, expected) in scripts {
        for (name, mut realm) in [
            (
                "Boa",
                Realm::boa(Rc::new(crate::tests::EmptyDocument)).unwrap(),
            ),
            ("normal", runtime(false).into_realm()),
            ("stress", runtime(true).into_realm()),
        ] {
            let outcome = realm.evaluate_script(s);
            if outcome.as_ref().ok() != Some(expected) {
                errors.push(format!("{name} {s}: {outcome:?} expected {expected:?}"));
            }
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn descriptors_prototypes_and_reflection() {
    compare(&[
        (
            "let o={};Object.defineProperty(o,'x',{value:1});o.x=2;o.x",
            Number(1.),
        ),
        (
            "let o={};Object.defineProperty(o,'x',{value:NaN});Reflect.defineProperty(o,'x',{value:NaN})",
            Boolean(true),
        ),
        (
            "let o={};Object.defineProperty(o,'x',{value:-0});Reflect.defineProperty(o,'x',{value:0})",
            Boolean(false),
        ),
        (
            "let o={get x(){return this.y},y:3};let b=Object.create(o);b.y=4;b.x",
            Number(4.),
        ),
        (
            "let a={set val(x){this.x=x}};let b=Object.create(a);b.val=3;b.x",
            Number(3.),
        ),
        (
            "let o={};Object.defineProperty(o,'x',{get:()=>({n:7})});o.x.n",
            Number(7.),
        ),
        (
            "let o={};Object.defineProperties(o,{x:{value:1},y:{value:2}});o.x+o.y",
            Number(3.),
        ),
        (
            "let o={x:4};Object.freeze(o);Object.isFrozen(o)&&!Reflect.set(o,'x',5)",
            Boolean(true),
        ),
        (
            "let o={x:4};Object.seal(o);Object.isSealed(o)&&Reflect.set(o,'x',5)&&!Reflect.deleteProperty(o,'x')",
            Boolean(true),
        ),
        (
            "let a={};let b=Object.create(a);Reflect.setPrototypeOf(a,b)",
            Boolean(false),
        ),
        (
            "let o=Object.create(null);Object.getPrototypeOf(o)===null",
            Boolean(true),
        ),
        (
            "let a={x:1};let b={__proto__:a};'x' in b && !b.hasOwnProperty('x')",
            Boolean(true),
        ),
        (
            "let a={x:1};Object.getOwnPropertyDescriptor(a,'x').enumerable",
            Boolean(true),
        ),
        (
            "let o={a:1,3:3,1:2};delete o.a;o.a=4;Object.keys(o)[0]",
            ScriptValue::String("1".into()),
        ),
        (
            "let a=[3,,4];a.length=1;!(2 in a)&&a.length===1",
            Boolean(true),
        ),
        ("let a=[];a[9]=1;a.length", Number(10.)),
        (
            "function F(n){this.n=n} F.prototype.x=3; let o=new F(4);o instanceof F && o.n+o.x===7",
            Boolean(true),
        ),
        ("function F(){return new.target} new F()===F", Boolean(true)),
        (
            "let f=function(x){return this.n+x};f.call({n:2},5)",
            Number(7.),
        ),
        ("Reflect.apply((x,y)=>x+y,null,[3,4])", Number(7.)),
        (
            "Object.is(-0,0)===false && Object.is(NaN,NaN)",
            Boolean(true),
        ),
        (
            "let x={}; Object.preventExtensions(x);!Reflect.set(x,'y',1)",
            Boolean(true),
        ),
        ("Object.assign({a:1},{a:2}).a", Number(2.)),
        (
            "let p={};let o=Object.create(p);p.isPrototypeOf(o)",
            Boolean(true),
        ),
    ]);
}

#[test]
fn bigint_semantics() {
    compare(&[
        ("typeof 2n", ScriptValue::String("bigint".into())),
        (
            "(2n**128n-1n).toString(16)",
            ScriptValue::String("ffffffffffffffffffffffffffffffff".into()),
        ),
        (
            "BigInt.asUintN(64,-1n)===18446744073709551615n",
            Boolean(true),
        ),
        ("BigInt.asIntN(8,255n)===-1n", Boolean(true)),
        ("0xf_fn+1n===256n && BigInt('0b100')===4n", Boolean(true)),
        ("(1n<<100n)>>95n===32n", Boolean(true)),
        ("-7n/2n===-3n && -7n%2n===-1n", Boolean(true)),
        ("let x=2n; x++===2n && x===3n", Boolean(true)),
        (
            "9007199254740993n>9007199254740992 && 1n<1.5 && 2n=='2'",
            Boolean(true),
        ),
        ("try{1n+1}catch(e){42}", Number(42.)),
        ("try{1n/0n}catch(e){42}", Number(42.)),
    ]);
}

#[test]
fn typed_arrays_and_data_views() {
    compare(&[
        (
            "let b=new ArrayBuffer(8);let v=new DataView(b);v.setUint16(1,0x1234);new Uint8Array(b)[2]",
            Number(0x34 as f64),
        ),
        (
            "let b=new ArrayBuffer(8);let v=new DataView(b,1,4);v.setUint32(0,42,true);v.getUint32(0,true)",
            Number(42.),
        ),
        ("let v=new Int8Array([255,128]);v[0]+v[1]", Number(-129.)),
        (
            "let a=new Uint8ClampedArray([1.5,2.5,256]);a[0]+a[1]+a[2]",
            Number(259.),
        ),
        (
            "let v=new Float32Array(3);v[1]=-0;Object.is(v[1],-0)",
            Boolean(true),
        ),
        ("let v=new Float64Array(2);v[1]=0.25;v[1]", Number(0.25)),
        (
            "let a=new Uint16Array([1,2,3]);let b=a.subarray(1);b[0]=7;a[1]",
            Number(7.),
        ),
        (
            "let a=new Uint16Array([1,2,3]);let b=a.slice(1);b[0]=7;a[1]",
            Number(2.),
        ),
        (
            "let a=new Uint8Array([1,2,3]);a.set(a.subarray(0,2),1);a[2]",
            Number(2.),
        ),
        (
            "let b=new ArrayBuffer(4);let a=new Int16Array(b);a.byteLength===4 && a.length===2 && a.buffer===b",
            Boolean(true),
        ),
        (
            "ArrayBuffer.isView(new DataView(new ArrayBuffer(0)))",
            Boolean(true),
        ),
        (
            "let a=new BigInt64Array(1);a[0]=0xffffffffffffffffn;a[0]===-1n",
            Boolean(true),
        ),
        (
            "let a=new BigUint64Array(1);a[0]=-1n;a[0]===18446744073709551615n",
            Boolean(true),
        ),
        (
            "try{new Int32Array(new ArrayBuffer(5))}catch(e){42}",
            Number(42.),
        ),
        (
            "try{new DataView(new ArrayBuffer(4),1,2).getUint32(0)}catch(e){42}",
            Number(42.),
        ),
        ("try{new Uint32Array(1)[0]=1n}catch(e){42}", Number(42.)),
        ("Uint32Array.BYTES_PER_ELEMENT", Number(4.)),
    ]);
}

#[test]
fn buffer_growth_detachment_and_limits() {
    for stress in [false, true] {
        for (s, expected) in [
            (
                "let b=new ArrayBuffer(4,{maxByteLength:12});let a=new Int16Array(b);b.resize(9);a.length",
                Number(4.),
            ),
            (
                "let b=new ArrayBuffer(6,{maxByteLength:10});let a=new Int16Array(b,2,2);b.resize(3);a.length",
                Number(0.),
            ),
            (
                "let b=new ArrayBuffer(4);let a=new Uint8Array(b);a[1]=8;let t=b.transfer();b.detached && a.length===0 && new Uint8Array(t)[1]===8",
                Boolean(true),
            ),
            (
                "let b=new SharedArrayBuffer(4,{maxByteLength:8});let a=new Uint8Array(b);b.grow(8);a.length",
                Number(8.),
            ),
            ("let a=new Float16Array([1.5]);a[0]", Number(1.5)),
        ] {
            assert_eq!(
                runtime(stress).into_realm().evaluate_script(s).unwrap(),
                expected,
                "{s}"
            );
        }
        let rt = Runtime::new(Limits {
            stress_gc: stress,
            buffer_bytes: 8,
            ..Limits::default()
        })
        .unwrap();
        let monitor = rt.monitor();
        let mut realm = rt.into_realm();
        realm.evaluate_script("new Float64Array(1)").unwrap();
        assert_eq!(
            realm
                .evaluate_script("new Uint8Array(1)")
                .unwrap_err()
                .kind(),
            ExceptionKind::Limit
        );
        assert_eq!(monitor.stats().buffer_bytes, 8);
    }
}

#[test]
fn grouping_insertion_and_set_like_operands() {
    for stress in [false, true] {
        for script in [
            "let key=Symbol('x');let a=Object.groupBy([2,3,4],x=>x%2?key:'__proto__');Object.getPrototypeOf(a)===null&&a[key][0]===3&&a.__proto__.join()==='2,4'",
            "let key={};let m=Map.groupBy([1,2,3],(x,i)=>i===1?key:NaN);m.size===2&&m.get(key)[0]===2&&m.get(NaN).join()==='1,3'",
            "let closed=0;let it={[Symbol.iterator](){return this},next(){return {value:1}},return(){closed++;throw 2}};try{Object.groupBy(it,()=>({toString(){throw 1}}))}catch(e){e===1&&closed===1}",
            "let m=new Map();m.getOrInsertComputed(-0,k=>{m.set(k,8);return 1/k})===Infinity&&m.getOrInsert(0,3)===Infinity",
            "let k={},m=new WeakMap();m.getOrInsert(k,undefined);m.getOrInsertComputed(k,()=>{throw 1})===undefined&&m.has(k)",
            "let s=new Set([1,2]);let o={size:2,keys(){throw 2},has(v){s.delete(2);return v===1}};s.isSubsetOf(o)&&s.size===1",
            "let s=new Set([1,2]);let o={size:2,keys(){throw 2},has(v){s.clear();return v===1}};[...s.difference(o)].join()==='2'",
            "let s=new Set([1,2,3]);let o={size:2,has(){throw 1},keys(){return [3,2,3].values()}};[...s.intersection(o)].join()==='3,2'&&[...s.symmetricDifference(o)].join()==='1'",
            "let n=0;let s=new Set([1]);let o={size:1,has(){},keys(){return {next(){return {value:2}},return(){n++;return {}}}}};!s.isSupersetOf(o)&&n===1",
            "let s=new Set([1]);let o={size:0,has(){},keys(){s.add(2);return [3,3].values()}};[...s.union(o)].join()==='1,2,3'&&s.isDisjointFrom(o)",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(script)
                    .unwrap_or_else(|e| panic!("{script}: {e:?}")),
                Boolean(true),
                "{script}"
            );
        }
    }
}

#[test]
fn keyed_collections_and_iteration() {
    compare(&[
        (
            "let a={};let m=new Map([[a,1],[a,2]]);m.get(a)+m.size",
            Number(3.),
        ),
        ("let s=new Set([NaN,NaN,-0,+0,1,'1']);s.size", Number(4.)),
        (
            "let m=new Map();m.set(-0,1);Object.is(m.keys().next().value,0)",
            Boolean(true),
        ),
        (
            "let m=new Map();m.set('a',1).set('b',2);m.delete('a');m.set('a',3);m.entries().next().value[0]",
            ScriptValue::String("b".into()),
        ),
        (
            "let s=new Set([1]);let i=s.keys();i.next();i.next();s.add(2);i.next().done",
            Boolean(true),
        ),
        (
            "let m=new Map([[1,2]]),n=0;m.forEach((v,k,t)=>{n+=v;if(k===1)t.set(2,4)});n",
            Number(6.),
        ),
        ("let s=new Set('🚀🚀1');s.size", Number(2.)),
        (
            "let s=new Set([1,2,3]);let t=new Set(s);t.has(3)",
            Boolean(true),
        ),
        ("let o={},m=new WeakMap([[o,9]]);m.get(o)", Number(9.)),
        (
            "let w=new WeakSet();let o={};w.add(o);w.delete(o)&&!w.has(o)",
            Boolean(true),
        ),
        ("try{new WeakMap().set(0,1)}catch(e){42}", Number(42.)),
        ("let x={};new WeakRef(x).deref()===x", Boolean(true)),
        (
            "let s=Symbol('x');typeof s==='symbol'&&s!==Symbol('x')&&s.description==='x'",
            Boolean(true),
        ),
        (
            "Symbol.for('x')===Symbol.for('x')&&Symbol.keyFor(Symbol.for('x'))==='x'",
            Boolean(true),
        ),
        (
            "let s=Symbol('s');let a={[s]:7,x:8};Reflect.ownKeys(a)[1]===s && Object.keys(a).length===1 && a[s]===7",
            Boolean(true),
        ),
        (
            "let o={};o[Symbol('k')]=1;typeof Object.getOwnPropertySymbols(o)[0]",
            ScriptValue::String("symbol".into()),
        ),
        (
            "let i=[3,5][Symbol.iterator]();i[Symbol.iterator]()===i&&i.next().value===3",
            Boolean(true),
        ),
        (
            "let threw=0;let it={ [Symbol.iterator](){return this}, next(){return {value:2,done:false}}, return(){threw++;return {}}};try{new Map(it)}catch(e){}threw",
            Number(1.),
        ),
    ]);
}

#[test]
fn weak_keys_and_finalizers_across_jobs() {
    for stress in [false, true] {
        let mut rt = runtime(stress);
        rt.register("gc", |cb| {
            cb.collect();
            Response::Primitive(Undefined)
        })
        .unwrap();
        let mut r = rt.into_realm();
        let mut check = |s: &str, expected: ScriptValue| {
            assert_eq!(
                r.evaluate_script(s).unwrap_or_else(|e| panic!("{s} {e:?}")),
                expected,
                "{s}"
            );
        };
        check(
            "let a={},b={},c={x:7},m=new WeakMap(),n=new WeakMap();m.set(a,b);n.set(b,c);let w=new WeakRef(c);b=null;c=null;gc();w.deref().x",
            Number(7.),
        );
        check("gc();n.get(m.get(a)).x", Number(7.));
        check("a=null;gc();w.deref()", Undefined);
        check(
            "let q={},s=new WeakMap();s.set(q,{back:q});let wr=new WeakRef(q);q=null;gc();wr.deref()!==undefined",
            Boolean(true),
        );
        check("wr.deref()", Undefined);
        check(
            "let key=Symbol('k'),wk=new WeakMap();wk.set(key,4);wk.get(key)",
            Number(4.),
        );
        check(
            "try{wk.set(Symbol.for('registered'),1)}catch(e){42}",
            Number(42.),
        );
        check(
            "let cleaned=0,reg=new FinalizationRegistry(h=>{gc();cleaned+=h.value});let t={};reg.register(t,{value:2});t=null;gc();cleaned",
            Number(0.),
        );
        check("cleaned", Number(2.));
        check(
            "let token={};reg.register({}, {value:3},token);reg.unregister(token)",
            Boolean(true),
        );
        check("cleaned", Number(2.));
    }
}

// V8 14.6 and the specification preserve the cursor here. The current
// Boa fork incorrectly reports exhaustion after clear and reinsertion.
#[test]
fn live_set_cursor_survives_clear() {
    for stress in [false, true] {
        let mut r = runtime(stress).into_realm();
        assert_eq!(
            r.evaluate_script(
                "let s=new Set([1,2]);let i=s.values();i.next();s.clear();s.add(3);i.next().value"
            )
            .unwrap(),
            Number(3.)
        );
    }
}

#[test]
fn array_operations() {
    compare(&[
        (
            "let a=[1,2,3]; a.map((v,i)=>{if(i===0)delete a[1];return v*2}).join('-')",
            ScriptValue::String("2--6".into()),
        ),
        (
            "let a=[2];a.unshift(0,1);a.push(3);a.shift()+a.pop()+a.reduce((a,b)=>a+b,0)",
            Number(6.),
        ),
        (
            "Array.from(new Set([2,3]),x=>x*2).join()",
            ScriptValue::String("4,6".into()),
        ),
        (
            "let a=[1];a.push(a);a.join()",
            ScriptValue::String("1,".into()),
        ),
        (
            "[1,[2,[3]]].flat(2).reverse().slice(1).join()",
            ScriptValue::String("2,1".into()),
        ),
        (
            "let a=[1,2,3];delete a[1]; a.includes(undefined)&&a.indexOf(undefined)===-1&&a.lastIndexOf(3,-1)===2",
            Boolean(true),
        ),
    ])
}

#[test]
fn array_copy_sort_and_splice() {
    compare(&[
        (
            "let a=[0,1,2,3];a.copyWithin(1,0,3).join()",
            ScriptValue::String("0,0,1,2".into()),
        ),
        (
            "let a=[0,1,2,3];delete a[1];let b=a.splice(1,1,5,6);!(0 in b)&&b.length===1&&a.join()==='0,5,6,2,3'",
            Boolean(true),
        ),
        (
            "let a=[1,2,3,4];let b=a.splice(-3,2);a.join()+'|'+b.join()",
            ScriptValue::String("1,4|2,3".into()),
        ),
        (
            "let a=[3,2,1];try{a.sort(()=>{throw 1})}catch(e){}a.join()",
            ScriptValue::String("3,2,1".into()),
        ),
        (
            "let a=[3,2,1,0];a.sort((x,y)=>x%2-y%2).join()",
            ScriptValue::String("2,0,3,1".into()),
        ),
        (
            "let a=[1,2,3,undefined];delete a[1];a.sort();!(3 in a)&&2 in a&&a[2]===undefined",
            Boolean(true),
        ),
        (
            "let o={0:2,length:2};o[Symbol.isConcatSpreadable]=true;let a=[1].concat(o,3);!(2 in a)&&a.join()==='1,2,,3'",
            Boolean(true),
        ),
        (
            "let n=0;let a=[1];Object.defineProperty(a,Symbol.iterator,{get(){n++;return Array.prototype.values}});Array.from(a);n",
            Number(1.),
        ),
    ])
}

#[test]
fn explicit_reflect_receivers() {
    compare(&[
        (
            "let p={set x(v){this.y=v},get x(){return this.y}};let a=Object.create(p),b={};Reflect.set(a,'x',7,b);a.y===undefined&&Reflect.get(a,'x',b)===7",
            Boolean(true),
        ),
        (
            "let a={x:1},b={};Object.defineProperty(b,'x',{value:2,writable:true});Reflect.set(a,'x',3,b)&&a.x===1&&b.x===3&&!Object.getOwnPropertyDescriptor(b,'x').enumerable",
            Boolean(true),
        ),
        (
            "let a={};!Reflect.set(a,'x',2,undefined)&&!('x' in a)",
            Boolean(true),
        ),
        (
            "let a={x:1},b={};Object.freeze(b);Reflect.set(a,'x',2,b)",
            Boolean(false),
        ),
        (
            "let a={get x(){'use strict';return this}};Reflect.get(a,'x',undefined)===undefined",
            Boolean(true),
        ),
    ])
}

#[test]
fn proxy_traps_and_invariants() {
    compare(&[
        (
            "let t={x:1},p=new Proxy(t,{});p.x=3;p.y=4;t.x+t.y",
            Number(7.),
        ),
        (
            "let s=Symbol(),t={},p=new Proxy(t,{get(a,b,c){return a===t&&b===s&&c===p}});p[s]",
            Boolean(true),
        ),
        (
            "let t={x:2},p=new Proxy(t,{get(a,b,c){return Reflect.get(a,b,c)+1}});Object.create(p).x",
            Number(3.),
        ),
        (
            "let t={},p=new Proxy(t,{set(a,b,c,d){a[b]=c*2;return d===p}});p.x=4;t.x",
            Number(8.),
        ),
        (
            "let t={x:1},p=new Proxy(t,{has(){return false},deleteProperty(){return true}});!('x' in p)&&delete p.x&&t.x===1",
            Boolean(true),
        ),
        (
            "let p=new Proxy({},{getOwnPropertyDescriptor(){return {value:7,enumerable:true,configurable:true}},ownKeys(){return ['x']}});Object.keys(p)[0]==='x'&&Object.getOwnPropertyDescriptor(p,'x').value===7",
            Boolean(true),
        ),
        (
            "let t={},p=new Proxy(t,{defineProperty(a,b,d){return Reflect.defineProperty(a,b,d)}});Object.defineProperty(p,'x',{value:9});t.x",
            Number(9.),
        ),
        (
            "let t={},p=new Proxy(t,{setPrototypeOf(a,b){return Reflect.setPrototypeOf(a,b)},getPrototypeOf(a){return Object.getPrototypeOf(a)}});Object.setPrototypeOf(p,{x:3});Object.getPrototypeOf(p).x",
            Number(3.),
        ),
        (
            "let t={},p=new Proxy(t,{preventExtensions(a){return Reflect.preventExtensions(a)},isExtensible(a){return Reflect.isExtensible(a)}});Reflect.preventExtensions(p)&&!Object.isExtensible(p)",
            Boolean(true),
        ),
        (
            "let p=new Proxy(function(){},{apply(t,b,a){return b.x+a[0]},construct(t,a,n){return {x:n===p?a[0]:0}}});p.call({x:2},3)+new p(4).x",
            Number(9.),
        ),
        (
            "let r=Proxy.revocable([],{});let ok=Array.isArray(r.proxy);r.revoke();r.revoke();try{Array.isArray(r.proxy)}catch(e){ok}",
            Boolean(true),
        ),
        (
            "let r=Proxy.revocable({x:9},{get(t,k){r.revoke();return t[k]}});let n=r.proxy.x;try{r.proxy.x}catch(e){n}",
            Number(9.),
        ),
        (
            "let p=new Proxy(Object.freeze({x:0}),{get(){return -0}});try{p.x}catch(e){1}",
            Number(1.),
        ),
        (
            "let p=new Proxy(Object.freeze({x:1}),{set(){return true}});try{p.x=2}catch(e){1}",
            Number(1.),
        ),
        (
            "let p=new Proxy(Object.seal({x:1}),{has(){return false}});try{'x' in p}catch(e){1}",
            Number(1.),
        ),
        (
            "let p=new Proxy(Object.seal({x:1}),{deleteProperty(){return true}});try{delete p.x}catch(e){1}",
            Number(1.),
        ),
        (
            "let p=new Proxy({},{ownKeys(){return ['x','x']}});try{Reflect.ownKeys(p)}catch(e){1}",
            Number(1.),
        ),
        (
            "let p=new Proxy(Object.freeze({x:1}),{ownKeys(){return []}});try{Reflect.ownKeys(p)}catch(e){1}",
            Number(1.),
        ),
        (
            "let p=new Proxy(Object.freeze({}),{getPrototypeOf(){return null}});try{Object.getPrototypeOf(p)}catch(e){1}",
            Number(1.),
        ),
        (
            "let p=new Proxy({},{preventExtensions(){return true}});try{Reflect.preventExtensions(p)}catch(e){1}",
            Number(1.),
        ),
        (
            "let p=new Proxy({},{isExtensible(){return false}});try{Object.isExtensible(p)}catch(e){1}",
            Number(1.),
        ),
        (
            "let p=new Proxy(function(){},{construct(){return 1}});try{new p()}catch(e){1}",
            Number(1.),
        ),
    ])
}

#[test]
fn proxy_descriptor_presence_and_new_target() {
    compare(&[
        (
            "let t={x:1},s;let p=new Proxy(t,{defineProperty(t,k,d){s=Object.keys(d).join();return true}});p.x=3;s",
            ScriptValue::String("value".into()),
        ),
        (
            "let p=new Proxy({},{defineProperty(){return true}});Reflect.defineProperty(p,'x',{value:3})",
            Boolean(true),
        ),
        (
            "let p=new Proxy({},{defineProperty(){return true}});try{Reflect.defineProperty(p,'x',{configurable:false})}catch(e){1}",
            Number(1.),
        ),
        (
            "let p=new Proxy({},{getOwnPropertyDescriptor(){return {value:1}}});try{Object.getOwnPropertyDescriptor(p,'x')}catch(e){1}",
            Number(1.),
        ),
        (
            "function A(){this.t=new.target}let P=new Proxy(A,{});let i=new P();i.t===P&&i instanceof A",
            Boolean(true),
        ),
        (
            "function A(){this.t=new.target}function B(){}let P=new Proxy(A,{});let i=Reflect.construct(P,[],B);i.t===B&&i instanceof B",
            Boolean(true),
        ),
        (
            "let p=new Proxy(Object.freeze({}),{setPrototypeOf(){return true}});try{Reflect.setPrototypeOf(p,null)}catch(e){1}",
            Number(1.),
        ),
        (
            "let p=new Proxy({},{getOwnPropertyDescriptor(){return {get:undefined,value:1}}});try{Object.getOwnPropertyDescriptor(p,'x')}catch(e){1}",
            Number(1.),
        ),
    ])
}

#[test]
fn proxy_lifetime_and_recursion() {
    for stress in [false, true] {
        let mut rt = runtime(stress);
        rt.register("gc", |cb| {
            cb.collect();
            Response::Primitive(Undefined)
        })
        .unwrap();
        let mut r = rt.into_realm();
        let eval =
            "let r=Proxy.revocable({x:7},{get get(){r.revoke();gc();return t=>t.x}});r.proxy.x";
        assert_eq!(r.evaluate_script(eval).unwrap(), Number(7.));
        assert_eq!(
            r.evaluate_script("try{r.proxy.x}catch(e){1}").unwrap(),
            Number(1.)
        );
        let recurse = "let p=new Proxy({},{get(){return p.x}});try{p.x}catch(e){1}";
        assert_eq!(
            r.evaluate_script(recurse).unwrap_err().kind(),
            ExceptionKind::Limit
        );
        assert_eq!(
            r.evaluate_script("new Proxy({x:2},{}).x").unwrap(),
            Number(2.)
        );
    }
}

#[test]
fn error_stack_uses_bounded_offsets() {
    for stress in [false, true] {
        for script in [
            "function f(n){return n?f(n-1):Error('private').stack}let s=f(40);s.split('\\n').length===32&&!s.includes('private')&&s.startsWith('at <script>+')",
            "let e=Error();let s=e.stack;try{e.stack=1}catch(err){err instanceof TypeError && e.stack===s && !Object.hasOwn(e,'stack')}",
            "let e=Error();let s=e.stack;e.stack='new';e.stack==='new'&&delete e.stack&&e.stack===s",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm.evaluate_script(script).unwrap(),
                Boolean(true),
                "{script}"
            );
        }
    }
}

#[test]
fn javascript_error_objects() {
    compare(&[
        (
            "try{null.x}catch(e){e instanceof TypeError&&e instanceof Error&&e.constructor===TypeError}",
            Boolean(true),
        ),
        (
            "try{missing}catch(e){e instanceof ReferenceError}",
            Boolean(true),
        ),
        (
            "try{BigInt('no')}catch(e){e instanceof SyntaxError}",
            Boolean(true),
        ),
        ("try{1n/0n}catch(e){e instanceof RangeError}", Boolean(true)),
        (
            "let C=TypeError;TypeError=null;try{null.x}catch(e){e.constructor===C}",
            Boolean(true),
        ),
        (
            "let s='TypeError: not an exception object';try{throw s}catch(e){e===s}",
            Boolean(true),
        ),
        (
            "let x;try{try{null.x}catch(e){x=e;throw e}finally{1}}catch(e){x===e&&e instanceof Error}",
            Boolean(true),
        ),
        (
            "let e=TypeError('bad',{cause:42});e.cause===42&&e.toString()==='TypeError: bad'&&Object.keys(e).length===0",
            Boolean(true),
        ),
        (
            "let e=Error();!e.hasOwnProperty('message')&&e.toString()==='Error'",
            Boolean(true),
        ),
        (
            "let e=Error('m');e.name='';e.toString()",
            ScriptValue::String("m".into()),
        ),
        (
            "Object.prototype.toString.call(new URIError())",
            ScriptValue::String("[object Error]".into()),
        ),
        (
            "let a=new AggregateError(new Set([1,2]),'bad',{cause:4});a.errors[1]+a.cause",
            Number(6.),
        ),
        (
            "let e=Error({toString(){return 'custom'}});e.message",
            ScriptValue::String("custom".into()),
        ),
        (
            "let e=Object.create(Error.prototype);Object.prototype.toString.call(e)",
            ScriptValue::String("[object Object]".into()),
        ),
    ])
}

#[test]
fn typed_index_descriptors() {
    compare(&[
        (
            "let a=new Uint8Array([4,5]);let p=Object.getOwnPropertyDescriptor(a,'1');p.value===5&&p.configurable&&p.enumerable&&p.writable&&!Reflect.deleteProperty(a,'1')",
            Boolean(true),
        ),
        (
            "let a=new Uint8Array([7]);a['01']=3;a.x=1;a[Symbol()]=4;Object.keys(a).join()+'|'+Reflect.ownKeys(a).length",
            ScriptValue::String("0,01,x|4".into()),
        ),
        (
            "let a=new Int8Array(1);a[-1]=2;a['-0']=2;a[1.5]=3;a[NaN]=4;!('-0' in a)&&!(1 in a)&&!Object.hasOwn(a,'NaN')&&Object.keys(a).length===1",
            Boolean(true),
        ),
        (
            "let a=new Uint8Array([4]);!Reflect.defineProperty(a,'0',{writable:false})&&!Reflect.defineProperty(a,'0',{get(){return 2}})&&!Reflect.defineProperty(a,'1',{value:5})&&Reflect.defineProperty(a,'0',{value:257})&&a[0]===1",
            Boolean(true),
        ),
        (
            "let a=new Uint8Array([1]);Object.defineProperty(a,'length',{value:3});a.length===3&&Object.keys(a).length===1",
            Boolean(true),
        ),
        (
            "let a=new Uint8Array([1]);let o=Object.create(a);o[0]=8;o[2]=9;o[0]===8&&a[0]===1&&!(2 in o)",
            Boolean(true),
        ),
        (
            "let b=new ArrayBuffer(4,{maxByteLength:8});let a=new Uint16Array(b);b.resize(2);Reflect.ownKeys(a).length===1&&!Object.hasOwn(a,'1')",
            Boolean(true),
        ),
        (
            "let a=new Uint8Array(1);let p=Object.getPrototypeOf(Uint8Array.prototype);Object.getOwnPropertyDescriptor(p,'length').get.call(a)",
            Number(1.),
        ),
    ])
}

#[test]
fn primitive_conversion_order() {
    compare(&[
        (
            "let log='';let k={[Symbol.toPrimitive](hint){log+=hint;return 'x'}};let a={[k]:(log+='!',3)};a[k]+log",
            ScriptValue::String("3string!string".into()),
        ),
        ("let v={valueOf(){return 4}};let b=v++;b+v", Number(9.)),
        (
            "let a={valueOf(){return 9}};a==9&&a+2===11&&+a===9&&a<10",
            Boolean(true),
        ),
        ("let x=Symbol();!(x==1)&&!(x=='x')&&!(x==1n)", Boolean(true)),
        (
            "let e=Error('message');e+''",
            ScriptValue::String("Error: message".into()),
        ),
        (
            "let a={valueOf(){return 1},toString(){return 's'}};a+''+`${a}`",
            ScriptValue::String("1s".into()),
        ),
        (
            "let a={ [Symbol.toPrimitive](){return {}} };try{a+1}catch(e){e instanceof TypeError}",
            Boolean(true),
        ),
    ])
}

#[test]
fn descriptor_without_value_preserves_float_payload() {
    for stress in [false, true] {
        let mut realm = runtime(stress).into_realm();
        let script = "let b=new ArrayBuffer(4),bits=new Uint32Array(b),f=new Float32Array(b);
            bits[0]=0x7f800001;Reflect.defineProperty(f,'0',{writable:true})&&bits[0]===0x7f800001";
        assert_eq!(realm.evaluate_script(script).unwrap(), Boolean(true));
    }
}

#[test]
fn string_code_units_and_conversion() {
    compare(&[
        (
            r"let s='a😀b';s.length===4&&s[1]==='\uD83D'&&s.at(-2)==='\uDE00'&&s.codePointAt(1)===128512",
            Boolean(true),
        ),
        (
            r"let s=String.fromCodePoint(0xd800,0x61,0x1f600);s.charCodeAt(0)===55296&&s.slice(1)==='a😀'",
            Boolean(true),
        ),
        (
            "let x=Object('abc');Object.keys(x).join()==='0,1,2'&&!Reflect.deleteProperty(x,'1')&&!Reflect.set(x,'0','x')",
            Boolean(true),
        ),
        (
            "let s='xy';Object.getOwnPropertyNames(s).join()",
            ScriptValue::String("0,1,length".into()),
        ),
        (
            "let s='x';String.prototype.primitive=function(){'use strict';return typeof this};s.primitive()",
            ScriptValue::String("string".into()),
        ),
        (
            "let s='😀';Array.from(s).length===1&&s[Symbol.iterator]().next().value===s",
            Boolean(true),
        ),
        (
            "let s='abc';s.substring(2,1)+s.slice(-1)+s.slice(0,1)",
            ScriptValue::String("bca".into()),
        ),
        (
            "'ababa'.lastIndexOf('aba')===2&&'ababa'.indexOf('aba',1)===2&&'ababa'.endsWith('ba',3)",
            Boolean(true),
        ),
        (
            "'ab'.replaceAll('',(m,i)=>i)",
            ScriptValue::String("0a1b2".into()),
        ),
        (
            "'a-b--'.split('-').join('|')",
            ScriptValue::String("a|b||".into()),
        ),
        (
            "'abc'.padStart(6,'12').padEnd(8,'3')",
            ScriptValue::String("121abc33".into()),
        ),
        (
            "String.raw({raw:['a','b','c']},1,2)",
            ScriptValue::String("a1b2c".into()),
        ),
        (
            "String(Symbol('abc'))",
            ScriptValue::String("Symbol(abc)".into()),
        ),
        (
            "Number('42')+Number(2n)+new Number(3).valueOf()",
            Number(47.),
        ),
        (
            "Boolean('')===false&&Boolean([])&&Number.isSafeInteger(3)&&!Number.isFinite('42')",
            Boolean(true),
        ),
    ])
}

#[test]
fn unicode_transformations_in_scripts() {
    for stress in [false, true] {
        for script in [
            // Annex B substr is absent in the Boa fork. The expected result
            // also agrees with V8 14.6.
            "let s='abc';s.substring(2,1)+s.slice(-1)+s.substr(0,1)==='bca'",
            r"'e\u0301\ud800e\u0301'.normalize()==='é\ud800é'",
            r"'\udc00\ufb03'.normalize('NFKD')==='\udc00ffi'",
            r"'\ud800'.isWellFormed()===false&&'a\ud800😀'.toWellFormed()==='a�😀'",
            r"'ΟΣ\udfffΟΣ'.toLowerCase()==='ος\udfffος'",
            "'straße'.toUpperCase()==='STRASSE'",
            "'Iİ'.toLocaleLowerCase('tr-TR')==='ıi'&&'i'.toLocaleUpperCase(['az'])==='İ'",
            "try{'text'.normalize('bad')}catch(e){e instanceof RangeError}",
        ] {
            assert_eq!(
                runtime(stress)
                    .into_realm()
                    .evaluate_script(script)
                    .unwrap(),
                Boolean(true),
                "{script}"
            );
        }
    }
}

#[test]
fn spread_and_rest_iteration() {
    compare(&[
        (
            "function f(a,...rest){return rest.join()}f(1,...new Set([2,3]),4)",
            ScriptValue::String("2,3,4".into()),
        ),
        (
            "let f=(...v)=>[0,...v,,5];let a=f(...'abc');a.length===6&&!(4 in a)&&a[3]==='c'",
            Boolean(true),
        ),
        (
            "let o={a:1,...'xy',...{a:3},...null};o[0]+o[1]+o.a",
            ScriptValue::String("xy3".into()),
        ),
        ("[...'a😀b'].length", Number(3.)),
        (
            "let x={ [Symbol.split](s,n){return s+n}};'abc'.split(x,2)",
            ScriptValue::String("abc2".into()),
        ),
        (
            "let x={ [Symbol.replace](s,r){return r+s}};'abc'.replaceAll(x,'z')",
            ScriptValue::String("zabc".into()),
        ),
    ])
}

#[test]
fn regexp_escape_preserves_utf16() {
    for stress in [false, true] {
        for script in [
            r"RegExp.escape('a. /-\n\u2028\ud800😀')==='\\x61\\.\\x20\\/\\x2d\\n\\u2028\\ud800😀'",
            r"let text='9^.$[]{}()/|?*+\\';new RegExp('^'+RegExp.escape(text)+'$', 'u').test(text)",
            r"let touched=false;try{RegExp.escape({toString(){touched=true}})}catch(e){e instanceof TypeError&&!touched}",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm.evaluate_script(script).unwrap(),
                Boolean(true),
                "{script}"
            );
        }
    }
}

#[test]
fn regexp_construction() {
    // Boa differs from V8 on the source of a literal with an escaped slash.
    for stress in [false, true] {
        let mut realm = runtime(stress).into_realm();
        assert_eq!(
            realm.evaluate_script(r"let r=/a\/b/gim;r.source==='a\\/b'&&r.flags==='gim'&&r.global&&r.ignoreCase&&r.multiline").unwrap(),
            Boolean(true)
        );
    }
    compare(&[
        (
            "let r=/abc/g;r.lastIndex=4;let t=new RegExp(r);RegExp(r)===r&&t!==r&&t.flags==='g'&&t.lastIndex===0",
            Boolean(true),
        ),
        (
            "let r=new RegExp('a/b','ig');r.toString()",
            ScriptValue::String(r"/a\/b/gi".into()),
        ),
        (
            "let d=Object.getOwnPropertyDescriptor(/x/,'lastIndex');d.writable&&!d.configurable&&!d.enumerable",
            Boolean(true),
        ),
        (
            "try{new RegExp('(')}catch(e){e instanceof SyntaxError}",
            Boolean(true),
        ),
        (
            "try{'a'.includes(/a/)}catch(e){e instanceof TypeError}",
            Boolean(true),
        ),
        (
            "try{'a'.replaceAll(/a/,'b')}catch(e){e instanceof TypeError}",
            Boolean(true),
        ),
    ])
}

#[test]
fn regexp_execution() {
    compare(&[
        (
            r"let m=/(a|ab)c(d)?/.exec('zabc');m.index===1&&m[1]==='ab'&&m[2]===undefined&&m.input==='zabc'",
            Boolean(true),
        ),
        (
            r"let r=/a+/g;r.test('zaa')&&r.lastIndex===3&&!r.test('zaa')&&r.lastIndex===0",
            Boolean(true),
        ),
        (
            r"let r=/a/y;r.lastIndex=1;r.exec('ba')[0]==='a'&&r.lastIndex===2",
            Boolean(true),
        ),
        (
            r"let r=/a/y;r.exec('ba')===null&&r.lastIndex===0",
            Boolean(true),
        ),
        (
            r"/^\b[a-z]+\s\d{2,3}\b$/im.test('x\nTest 42\nz')",
            Boolean(true),
        ),
        (r"/^(\w+)\1$/.test('abcabc')", Boolean(true)),
        (
            r"/(?<x>a+)b\k<x>/.exec('aba').groups.x",
            ScriptValue::String("a".into()),
        ),
        (r"/a+?a/.exec('aaaa')[0].length", Number(2.)),
        (r"/(?:a?)*b/.test('b')", Boolean(true)),
        (r"/./u.exec('😀')[0].length", Number(2.)),
        (r"/./.exec('😀')[0].length", Number(1.)),
        (r"let r=/x/;r.exec=()=>({});r.test('y')", Boolean(true)),
        (
            r"let r=/x/g;Object.freeze(r);try{r.exec('x')}catch(e){e instanceof TypeError}",
            Boolean(true),
        ),
    ]);
    for stress in [false, true] {
        let mut realm = runtime(stress).into_realm();
        for source in [
            r"/(?<=([ab]+)([bc]+))$/.exec('abc').join(',')===',a,bc'",
            r"/(?<!x)b/.test('ab')&&!/(?<!x)b/.test('xb')",
            r"/(?<=😀)x/u.exec('😀x').index===2",
            r"/(?=(a+))a*b\1/.exec('baabac')[0]==='aba'",
            r"/(?!a)b/.test('ab')&&!/(?!a)a/.test('a')",
            r"/(?<=\1(a))b/.test('aab')",
            // V8 folds the Kelvin sign to ASCII only in Unicode mode.
            r"/\w/iu.test('K')&&!/\w/i.test('K')",
            r"let m=/(?<part>a)(b)?/d.exec('za');m.indices.groups.part===m.indices[1]&&m.indices[0][0]===1&&m.indices[1][1]===2&&m.indices[2]===undefined",
            r"/(a|(b))+/.exec('ba')[2]===undefined",
            r"/^😀+$/u.test('😀😀')",
            r"/^a.b$/s.test('a\nb')",
            r"RegExp.prototype.test.call({exec(){return null}},'a')===false",
            r"try{RegExp.prototype.test.call({exec(){return 0}},'a')}catch(e){e instanceof TypeError}",
        ] {
            assert_eq!(
                realm.evaluate_script(source).unwrap(),
                Boolean(true),
                "{source}"
            )
        }
    }
}
#[test]
fn regexp_work_limits() {
    for limits in [
        Limits {
            instructions: 1500,
            ..Limits::default()
        },
        Limits {
            operands: 64,
            ..Limits::default()
        },
    ] {
        let mut realm = Runtime::new(limits).unwrap().into_realm();
        assert_eq!(
            realm
                .evaluate_script("try{/^(a+)+$/.test('aaaaaaaaaaaaaaaaaaaa!')}catch(e){0}")
                .unwrap_err()
                .kind(),
            ExceptionKind::Limit
        );
    }
}

#[test]
fn regexp_match_and_search() {
    compare(&[
        (
            r"let r=/a/g;r.lastIndex=4;'ba'.search(r)===1&&r.lastIndex===4",
            Boolean(true),
        ),
        (r"'😀'.match(/(?:)/gu).length", Number(2.)),
        (
            r"'ab'.match(/z/g)===null&&'abc'.search('z')===-1",
            Boolean(true),
        ),
        (r"'aabc'.match('a+')[0]", ScriptValue::String("aa".into())),
        (
            r"'abaca'.match(/a./g).join(',')",
            ScriptValue::String("ab,ac".into()),
        ),
        (
            r"'abc'.search({[Symbol.search](s){return s.length}})",
            Number(3.),
        ),
        (
            r"'abc'.match({[Symbol.match](s){return s.length}})",
            Number(3.),
        ),
        (
            r"Object.keys(/x/.exec('x')).join(',')",
            ScriptValue::String("0,index,input,groups".into()),
        ),
    ]);
}

#[test]
fn function_arguments() {
    compare(&[
        (
            "function f(){return arguments}let a=f(1,2);a.length===2&&a[1]===2&&a.callee===f&&!Array.isArray(a)",
            Boolean(true),
        ),
        ("function f(){return ()=>arguments[0]}f(42)()", Number(42.)),
        ("function f(arguments){return arguments}f(7)", Number(7.)),
        (
            "function f(...args){return [...arguments][1]}f(2,3)",
            Number(3.),
        ),
        (
            "function f(x){'use strict';x=9;return arguments[0]}f(2)",
            Number(2.),
        ),
        (
            "function f(){'use strict';try{arguments.callee}catch(e){return e instanceof TypeError}}f()",
            Boolean(true),
        ),
    ])
}

#[test]
fn regexp_replace_and_split() {
    compare(&[
        (
            r"'a1b2'.replace(/([a-z])(\d)/g,'$2$1')",
            ScriptValue::String("1a2b".into()),
        ),
        (
            r"'ab'.replaceAll(/(?:)/g,'-')",
            ScriptValue::String("-a-b-".into()),
        ),
        (
            r"'abc'.replace(/(b)(z)?/,'$$:$1:$2:$12:$01:$&')",
            ScriptValue::String("a$:b::b2:b:bc".into()),
        ),
        (
            r"'abc'.replace(/(?<part>b)/,'$<part>!')",
            ScriptValue::String("ab!c".into()),
        ),
        (
            r"let r=/a/g;'aba'.replace(r,(v,i,s)=>{r.lastIndex=42;return i+s.length})",
            ScriptValue::String("3b5".into()),
        ),
        (
            r"let r=/(,)/g;r.lastIndex=1;let a='a,b,c'.split(r,4);a.join(':')==='a:,:b:,'&&r.lastIndex===1",
            Boolean(true),
        ),
        (
            r"'ab'.split(/(?:)/).join(',')",
            ScriptValue::String("a,b".into()),
        ),
        (r"''.split(/(?:)/).length", Number(0.)),
        (r"'😀x'.split(/(?:)/u).length", Number(2.)),
        (r"'a,b'.split(/(,)|(x)/)[2]===undefined", Boolean(true)),
    ]);
    for stress in [false, true] {
        let mut realm = runtime(stress).into_realm();
        for s in [
            r"let log='';let r=/a/g;let e=r.exec;r.exec=function(s){log+='e';return e.call(this,s)};'aa'.replace(r,()=>{log+='r';return ''});log==='eeerr'",
            r"'aba'.replace(/(?<a>a)/g,(m,a,i,s,g)=>g.a+i)==='a0ba2'",
            r"Number.prototype[Symbol.replace]=()=>{throw 1};'x3'.replace(3,'y')==='xy'",
            r"let x=/a/;x[Symbol.replace]=undefined;'/a/'.replace(x,'b')==='b'",
            r"let y=/b/;y.constructor={[Symbol.species]:function(p,f){return /a/y}};'bac'.split(y).join(',')==='b,c'",
        ] {
            assert_eq!(realm.evaluate_script(s).unwrap(), Boolean(true), "{s}")
        }
    }
}

#[test]
fn date_calendar_and_time_clip() {
    compare(&[
        (
            "new Date(-1).toISOString()",
            ScriptValue::String("1969-12-31T23:59:59.999Z".into()),
        ),
        (
            "new Date(8640000000000000).toISOString()",
            ScriptValue::String("+275760-09-13T00:00:00.000Z".into()),
        ),
        (
            "new Date(-8640000000000000).toISOString()",
            ScriptValue::String("-271821-04-20T00:00:00.000Z".into()),
        ),
        ("new Date(8640000000000001).toJSON()===null", Boolean(true)),
        ("Date.parse('1970-01-01T01:00:00+01:00')", Number(0.)),
        ("new Date(Date.UTC(2000,1,29)).getUTCDay()", Number(2.)),
        (
            "let d=new Date(0);d.setUTCMonth(-1);d.setUTCDate(0);d.toISOString()",
            ScriptValue::String("1969-11-30T00:00:00.000Z".into()),
        ),
        (
            "let d=new Date(NaN);d.setUTCFullYear(2000);d.getTime()",
            Number(946684800000.),
        ),
        (
            "new Date(0).toUTCString()",
            ScriptValue::String("Thu, 01 Jan 1970 00:00:00 GMT".into()),
        ),
        (
            "let d=new Date(123);d.valueOf=()=>0;new Date(d).getTime()",
            Number(123.),
        ),
        (
            "try{new Date(NaN).toISOString()}catch(e){e instanceof RangeError}",
            Boolean(true),
        ),
    ]);
    for stress in [false, true] {
        let mut realm = runtime(stress).into_realm();
        for s in [
            "new Date(1970,0,1).getTime()===0&&new Date(0).getTimezoneOffset()===0",
            "let t=Date.UTC(2024,1,29);let x=new Date(t);Date.parse(x.toString())===t&&Date.parse(x.toUTCString())===t",
            "typeof Date.now()==='number'&&typeof Date()==='string'&&Number.isFinite(new Date().getTime())",
            "let z=new Date(0);z+''===z.toString()&&+z===0",
        ] {
            assert_eq!(realm.evaluate_script(s).unwrap(), Boolean(true), "{s}")
        }
    }
}

#[test]
fn math_numbers_and_conversions() {
    compare(&[
        (
            "Math.max(-0,+0)===0&&1/Math.min(0,-0)===-Infinity",
            Boolean(true),
        ),
        (
            "1/Math.round(-0.5)===-Infinity&&Math.round(-1.5)===-1",
            Boolean(true),
        ),
        ("Math.imul(4294967295,3)", Number(-3.)),
        ("Math.clz32(0)", Number(32.)),
        ("Math.hypot(3,4)", Number(5.)),
        ("Math.hypot(NaN,Infinity)===Infinity", Boolean(true)),
        (
            "let x=0;Math.min(NaN,{valueOf(){x++;return 1}});x",
            Number(1.),
        ),
        (
            "Number.isNaN(Math.pow(1,Infinity))&&Number.isNaN((-1)**Infinity)",
            Boolean(true),
        ),
        (
            "Object.prototype.toString.call(Math)",
            ScriptValue::String("[object Math]".into()),
        ),
    ]);
    for stress in [false, true] {
        let mut realm = runtime(stress).into_realm();
        assert_eq!(
            realm
                .evaluate_script("let x=Math.random();x>=0&&x<1&&Math.f16round(65520)===Infinity")
                .unwrap(),
            Boolean(true)
        );
    }
}

#[test]
fn regexp_dynamic_pattern_limits() {
    for source in [
        "new RegExp('a'.repeat(65))",
        "let r=/x/g;r.exec=()=>({0:'x'});'a'.replace(r,'')",
    ] {
        let mut realm = Runtime::new(Limits {
            operands: 64,
            ..Limits::default()
        })
        .unwrap()
        .into_realm();
        assert_eq!(
            realm.evaluate_script(source).unwrap_err().kind(),
            ExceptionKind::Limit
        );
    }
}

#[test]
fn regexp_match_all() {
    compare(&[
        (
            "let r=/a/g;r.lastIndex=1;let i='aa'.matchAll(r);r.lastIndex=0;i.next().value.index===1&&i.next().done&&r.lastIndex===0",
            Boolean(true),
        ),
        (
            "let i=/x/[Symbol.matchAll]('xx');!i.next().done&&i.next().done&&i.next().done",
            Boolean(true),
        ),
        (
            "try{'a'.matchAll(/a/)}catch(e){e instanceof TypeError}",
            Boolean(true),
        ),
        (
            "Object.prototype.toString.call(''.matchAll())",
            ScriptValue::String("[object RegExp String Iterator]".into()),
        ),
        (
            "let i=''.matchAll();i[Symbol.iterator]()===i",
            Boolean(true),
        ),
    ]);
    for stress in [false, true] {
        let mut realm = runtime(stress).into_realm();
        for source in [
            "let c=0,r=/a/g;r.constructor={[Symbol.species]:function(){return {exec(){c++;return null}}}};let it='a'.matchAll(r);c===0&&it.next().done&&it.next().done&&c===1",
            "let iter='a😀b'.matchAll(/(?:)/gu);Array.from(iter,m=>m.index).join(',')==='0,1,3,4'",
            "let x='abc'.matchAll(/(?<name>.)/dg);x.next().value.groups.name==='a'&&x.next().value.indices.groups.name[0]===1",
            "let next=Object.getPrototypeOf(x).next;try{next.call({})}catch(e){e instanceof TypeError}",
            "let original=/a/g;let matcher;original.constructor={[Symbol.species]:function(){matcher=this;this.exec=()=>null}};original.lastIndex=-1;original[Symbol.matchAll]('a');Object.is(matcher.lastIndex,0)",
        ] {
            assert_eq!(
                realm.evaluate_script(source).unwrap(),
                Boolean(true),
                "{source}"
            )
        }
    }
}

#[test]
fn regexp_unicode_and_modifiers() {
    for stress in [false, true] {
        let mut realm = runtime(stress).into_realm();
        for source in [
            r"/^\p{Script=Han}+$/u.test('𠮷人')",
            r"/^\p{scx=Hira}$/u.test('ー')&&!/\p{sc=Hira}/u.test('ー')",
            r"/^\p{L}\p{gc=Decimal_Number}$/u.test('é३')",
            r"/\p{Extended_Pictographic}/u.test('😀')&&/\p{Emoji}/u.test('😀')",
            r"/\p{Cs}/u.test('\uD800')&&/\P{ASCII}/u.test('ß')",
            r"/\P{Lowercase_Letter}/iu.test('a')&&!/\P{Lowercase_Letter}/iv.test('a')",
            r"/^[\p{ASCII}&&\p{Letter}]+$/v.test('aB')&&!/[\p{ASCII}&&\p{Letter}]/v.test('0')",
            r"/^[[a-z]--[aeiou]]+$/v.test('xyz')&&!/[[a-z]--[aeiou]]/v.test('a')",
            r"/^[a-z]+$/iu.test('Kſ')&&!/[a-z]/i.test('K')",
            r"/(?i:a)b/.test('Ab')&&!/(?i:a)b/.test('AB')",
            r"/(?-i:a)b/i.test('aB')&&!/(?-i:a)b/i.test('AB')",
            r"/(?sm:^a.b$)/.test('z\na\nb\nz')",
            r"/^(a)(?i:\1)$/.test('aA')",
        ] {
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            )
        }
    }
}

#[test]
fn iterator_prototype_identity() {
    compare(&[
        (
            "let a=[].values(),m=new Map().values(),s=new Set().keys();Object.getPrototypeOf(a)!==Object.getPrototypeOf(m)&&m.next!==s.next&&s.next!==a.next",
            Boolean(true),
        ),
        (
            "let m=new Map().values();m.next();try{m.next.call(new Set().values())}catch(e){e instanceof TypeError}",
            Boolean(true),
        ),
        (
            "let a=Array.prototype.values.call(new Map([[1,2]]));a.next().done",
            Boolean(true),
        ),
        (
            "let a=new Uint8Array(1);Object.getPrototypeOf(a.values())===Object.getPrototypeOf([].values())",
            Boolean(true),
        ),
        (
            "let a=Object.getPrototypeOf(''.matchAll());Object.getPrototypeOf(a)===Object.getPrototypeOf(Object.getPrototypeOf([].values()))",
            Boolean(true),
        ),
        (
            "let it='ab'[Symbol.iterator]();Object.prototype.toString.call(it)",
            ScriptValue::String("[object String Iterator]".into()),
        ),
    ])
}

#[test]
fn array_iterator_reentrant_getters() {
    compare(&[
        (
            "let it=Array.prototype.values.call({get 0(){throw 1},1:42,length:2});try{it.next()}catch(e){}it.next().value",
            Number(42.),
        ),
        (
            "Array.prototype.values.call('a').next().value",
            ScriptValue::String("a".into()),
        ),
    ]);
    for stress in [false, true] {
        let mut realm = runtime(stress).into_realm();
        // V8 returns 2 then 3. The vendored Boa adapter panics on the
        // nested access, so run this regression directly on Boacam.
        for source in [
            "let it;let arr=[1,2,3];Object.defineProperty(arr,0,{get(){return it.next().value}});it=arr.values();it.next().value===2&&it.next().value===3",
            "let b=new ArrayBuffer(4);let a=new Uint8Array(b);let i=a.values();b.transfer();try{i.next()}catch(e){e instanceof TypeError}",
            "let buf=new ArrayBuffer(4,{maxByteLength:8});let v=new Uint8Array(buf,0,4);let iter=v.keys();buf.resize(2);let err=false;try{iter.next()}catch(e){err=e instanceof TypeError}buf.resize(4);err&&iter.next().value===0",
            "let view=new Uint8Array([42]);Object.defineProperty(view,'length',{value:0});view.values().next().value===42",
            "try{Uint8Array.prototype.values.call({})}catch(e){e instanceof TypeError}",
        ] {
            assert_eq!(
                realm.evaluate_script(source).unwrap(),
                Boolean(true),
                "{source}"
            )
        }
    }
}

#[test]
fn json_structures_and_callbacks() {
    compare(&[
        (
            r#"let x=JSON.parse('{"__proto__":3,"x":0,"x":1}');Object.getPrototypeOf(x)===Object.prototype&&x.__proto__===3&&x.x===1"#,
            Boolean(true),
        ),
        (
            r#"JSON.stringify({a:undefined,b:[undefined,NaN,Infinity]})"#,
            ScriptValue::String(r#"{"b":[null,null,null]}"#.into()),
        ),
        (
            r#"JSON.stringify({a:1,b:2},['b','a','b'])"#,
            ScriptValue::String(r#"{"b":2,"a":1}"#.into()),
        ),
        (
            r#"let a={};a.a=a;try{JSON.stringify(a)}catch(e){e instanceof TypeError}"#,
            Boolean(true),
        ),
        (
            r#"let o=JSON.parse('[1,2]',(k,v)=>k==='0'?undefined:v);o.length===2&&!(0 in o)"#,
            Boolean(true),
        ),
        (
            r#"try{JSON.parse('[1,]')}catch(e){e instanceof SyntaxError}"#,
            Boolean(true),
        ),
    ]);
    for stress in [false, true] {
        for source in [
            r#"JSON.parse(' 1.20e2 ',(k,v,{source})=>source)==='1.20e2'"#,
            r#"let log=[];JSON.parse('[1,2]',function(k,v,c){log.push(c.source);if(k==='0')this[1]=3;return v});log.join(',')==='1,,'"#,
            r#"JSON.stringify([JSON.rawJSON('9007199254740993')])==='[9007199254740993]'"#,
            r#"let raw=JSON.rawJSON('null');Object.isFrozen(raw)&&JSON.isRawJSON(raw)&&!JSON.isRawJSON(new Proxy(raw,{}))"#,
            r#"JSON.stringify('\ud800')==='"\\ud800"'"#,
            r#"JSON.stringify(JSON.parse('{"\\ud800":1,"\\u0000":2}'))==='{"\\ud800":1,"\\u0000":2}'"#,
            r#"let a={b:1};JSON.stringify([a,a])==='[{"b":1},{"b":1}]'"#,
            r#"JSON.stringify(new Date(0))==='"1970-01-01T00:00:00.000Z"'"#,
            r#"JSON.stringify({x:[1]},null,2)==='{\n  "x": [\n    1\n  ]\n}'"#,
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            )
        }
    }
}

#[test]
fn iteration_and_switch() {
    compare(&[
        (
            "let a=[];for(const v of [1,2,3])a.push(()=>v);a[0]()+a[2]()",
            Number(4.),
        ),
        (
            "let done=false;let o={[Symbol.iterator](){return {next(){return {value:1}},return(){done=true;return {}}}}};for(let v of o){break}done",
            Boolean(true),
        ),
        (
            "let o=Object.create({a:1,b:2});Object.defineProperty(o,'a',{value:3});o.c=4;let keys='';for(let k in o)keys+=k;keys",
            ScriptValue::String("cb".into()),
        ),
        (
            "let v=0;switch(3){case 1:v++;break;default:v=3;case 2:v+=4}v",
            Number(7.),
        ),
        (
            "let i=0;switch(2){default:i++;case 2:i=9;break;case ++i:i++}i",
            Number(9.),
        ),
        (
            "function f({a:{b:c},d}){return c+d}f({a:{b:2},d:3})",
            Number(5.),
        ),
    ])
}

#[test]
fn json_resource_limits() {
    let base = Limits::default();
    for (limits, source) in [
        (
            Limits { frames: 32, ..base },
            "try{JSON.parse('['.repeat(100)+'0'+']'.repeat(100))}catch(e){0}",
        ),
        (
            Limits { frames: 32, ..base },
            "let o=0;for(let i=0;i<100;i++)o=[o];try{JSON.stringify(o)}catch(e){0}",
        ),
        (
            Limits {
                operands: 24,
                ..base
            },
            "JSON.stringify(new Array(30))",
        ),
        (
            Limits {
                text_units: 1024,
                ..base
            },
            r"JSON.stringify('\x00'.repeat(200))",
        ),
    ] {
        let mut realm = Runtime::new(limits).unwrap().into_realm();
        assert_eq!(
            realm.evaluate_script(source).unwrap_err().kind(),
            ExceptionKind::Limit,
            "{source}"
        );
    }
    let mut realm = runtime(false).into_realm();
    assert_eq!(realm.evaluate_script("let text='['.repeat(512)+'1'+']'.repeat(512);JSON.stringify(JSON.parse(text))===text").unwrap(),Boolean(true));
}

#[test]
fn bound_calls_and_construction() {
    compare(&[
        (
            "function plus(x,y){return this.n+x+y}let f=plus.bind({n:1},2);f.call({n:0},3)",
            Number(6.),
        ),
        (
            "function A(x){this.x=x;this.t=new.target}let B=A.bind(null,42);let c=new B();c instanceof B&&c instanceof A&&c.t===A&&c.x===42",
            Boolean(true),
        ),
        (
            "function f(x,...y){}let b=f.bind(null);b.name==='bound f'&&b.length===1&&!Object.hasOwn(b,'prototype')",
            Boolean(true),
        ),
        (
            "let b=(()=>1).bind(null);try{new b()}catch(e){e instanceof TypeError}",
            Boolean(true),
        ),
        (
            "let b=Function.prototype.call.bind(Object.prototype.hasOwnProperty);b({a:2},'a')",
            Boolean(true),
        ),
    ]);
}

#[test]
fn global_property_descriptors() {
    for stress in [false, true] {
        for source in [
            "let d=Object.getOwnPropertyDescriptor(globalThis,'JSON');d.value===JSON&&d.writable&&d.configurable&&!d.enumerable",
            "var x=1;let y=2;Object.keys(this).join(',')==='x'&&this.x===x&&!Object.hasOwn(this,'y')&&!Reflect.deleteProperty(this,'x')",
            "let v=1;Object.defineProperty(this,'a',{get(){return v},set(n){v=n}});a=42;a===42&&v===42",
            "let old=JSON;delete this.JSON;typeof JSON==='undefined'&&old.stringify(2)==='2'",
            "let JSON=42;JSON===42&&globalThis.JSON.parse('1')===1",
            "this.temp=7;temp===7&&Reflect.deleteProperty(globalThis,'temp')&&typeof temp==='undefined'",
            "Object.getPrototypeOf(globalThis)===Object.prototype&&globalThis===this",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn atomic_operations_revalidate_after_callbacks_and_wrap_at_element_width() {
    for stress in [false, true] {
        for source in [
            "let b=new ArrayBuffer(4);let a=new Int32Array(b);try{Atomics.load(a,{valueOf(){b.transfer();return 0}})}catch(e){e instanceof TypeError}",
            "let b=new ArrayBuffer(4,{maxByteLength:8});let a=new Uint8Array(b);try{Atomics.store(a,3,{valueOf(){b.resize(2);return 42}})}catch(e){e instanceof TypeError}",
            "let b=new ArrayBuffer(4);let a=new Int32Array(b);let order='';try{Atomics.compareExchange(a,0,{valueOf(){order+='a';b.transfer();return 1}},{valueOf(){order+='b';return 2}})}catch(e){order==='ab'&&e instanceof TypeError}",
            "let a=new Int8Array(1);Atomics.store(a,0,383.8)===383&&Atomics.add(a,0,1)===127&&Atomics.compareExchange(a,0,128,255)===-128&&a[0]===-1",
            "let a=new BigUint64Array(1);Atomics.store(a,0,-1n)===-1n&&Atomics.add(a,0,1n)===18446744073709551615n&&a[0]===0n",
            "let a=new Int32Array(new SharedArrayBuffer(8),4);let r=Atomics.waitAsync(a,0,1);let s=Atomics.waitAsync(a,0,0,0);!r.async&&r.value==='not-equal'&&!s.async&&s.value==='timed-out'",
            "let a=new Int32Array(1);let x=Atomics.add(a,0,{valueOf(){Atomics.store(a,0,41);return 1}});x===41&&a[0]===42",
            "try{Atomics.pause({valueOf(){throw 42}})}catch(e){e instanceof TypeError}",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn typed_array_sources_and_object_bindings() {
    for stress in [false, true] {
        for source in [
            "let n=0;let a=new Int16Array({[Symbol.iterator](){return [1,2,3].values()}});a.fill({valueOf(){n++;return 7}},-2)===a&&a[0]===1&&a[2]===7&&n===1",
            "let b=new ArrayBuffer(8,{maxByteLength:16});let a=new Uint16Array(b);a.fill(42,{valueOf(){b.resize(2);return 0}});a.length===1&&a[0]===42",
            "let a=new Uint8Array(2);a[Symbol.iterator]=null;try{new BigInt64Array(a)}catch(e){e instanceof TypeError}",
            "const {x:{a},y:b}={x:{a:2},get y(){return a+1}};try{b=1}catch(e){e instanceof TypeError&&b===3}",
            "var {x:y}={x:9};this.y===9",
            "try{let {a,b}={get a(){return b},b:2}}catch(e){e instanceof ReferenceError}",
            "let n={valueOf(){return '33'}};isFinite(n)&&!isNaN(n)&&BigInt(n)===33n&&BigInt.asUintN({valueOf(){return 5}},n)===1n",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn mapped_arguments() {
    compare(&[
        (
            "function f(x){let arguments=42;return arguments}f(1)",
            Number(42.),
        ),
        (
            "function f(x){arguments[0]=2;let a=x;x=3;return a*10+arguments[0]}f(1)",
            Number(23.),
        ),
        (
            "function f(x,x){arguments[0]=9;return x*10+arguments[1]}f(1,2)",
            Number(22.),
        ),
        ("function f(x,x){x=9;return arguments[0]}f(1)", Number(1.)),
        (
            "function f(x){delete arguments[0];arguments[0]=4;x=9;return arguments[0]}f(1)",
            Number(4.),
        ),
        (
            "function f(x){x=7;Object.freeze(arguments);x=9;return arguments[0]}f(1)",
            Number(7.),
        ),
        (
            "function f(x){Object.seal(arguments);x=9;return arguments[0]}f(1)",
            Number(9.),
        ),
        (
            "function f(x){Object.defineProperty(arguments,0,{get(){return 8}});x=7;return x*10+arguments[0]}f(1)",
            Number(78.),
        ),
        (
            "function f(x){let o={};Reflect.set(arguments,'0',42,o);return x+o[0]}f(2)",
            Number(44.),
        ),
        (
            "function f(x){let a=arguments;return {a,get(){return x},set(v){x=v}}}let o=f(1);o.set({n:3});let n=o.a[0].n;o.a[0]={n:4};n*10+o.get().n",
            Number(34.),
        ),
        (
            "function f(x){return Object.prototype.toString.call(arguments)==='[object Arguments]'}f(1)",
            Boolean(true),
        ),
        (
            "function f(x){x={n:42};return arguments}let a=f(1);let b={};a[0].n",
            Number(42.),
        ),
    ]);
}

#[test]
fn parameter_initialization() {
    compare(&[
        ("function f(a=2,b=a+3){return b}f()", Number(5.)),
        (
            "function f(a=b,b=2){}try{f()}catch(e){e instanceof ReferenceError}",
            Boolean(true),
        ),
        (
            "function f(a,b=arguments[0]){a=4;return arguments[0]+b}f(3)",
            Number(6.),
        ),
        (
            "function f(a,b=2,c){return b}f.length===1&&f(1,null)===null",
            Boolean(true),
        ),
        (
            "let x=42;function f(a=()=>x){let x=0;return a()}f()",
            Number(42.),
        ),
        (
            "function f(a,[b,,...c]){arguments[0]=8;return a+b+c[0]}f(1,[2,3,4])",
            Number(7.),
        ),
        (
            "function f([a]){return a}let closed=false;let it={[Symbol.iterator](){return this},next(){return {value:4,done:false}},return(){closed=true;return {}}};f(it)===4&&closed",
            Boolean(true),
        ),
        ("function f({a}={a:7}){return a}f()", Number(7.)),
        ("function f(a=arguments.length){return a}f()", Number(0.)),
    ]);
}

#[test]
fn default_parameter_var_environment() {
    // V8 returns 1 in each case. The vendored Boa backend instead throws
    // ReferenceError for these var declarations.
    for stress in [false, true] {
        for source in [
            "function f(a=1,b=()=>a){var a=2;return b()}f()",
            "function f(a=1){var a;return a}f()",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm.evaluate_script(source).unwrap(),
                Number(1.),
                "{source}"
            );
        }
    }
}

#[test]
fn nested_pattern_iteration() {
    for stress in [false, true] {
        for source in [
            "let s='';for(const {a:[b,{c=3}]} of [{a:[1,{}]},{a:[2,{c:4}]}])s+=b+c;s==='46'",
            "function f([{x:[a,...[b,c]]}]){return a+b+c}f([{x:[1,2,3]}])===6",
            "let log='';function it(k,v){return {[Symbol.iterator](){return this},next(){return {value:v,done:false}},return(){log+=k;throw 9}}}try{let [[{a}]]=it('o',it('i',null))}catch(e){log+=e instanceof TypeError}log==='iotrue'",
            "let log='';let inner={[Symbol.iterator](){return this},next(){throw 1},return(){log+='i';return {}}};let outer={[Symbol.iterator](){return this},next(){return {value:inner}},return(){log+='o';return {}}};try{let [[a]]=outer}catch(e){log+=e}log==='o1'",
            "let n=0;let it={[Symbol.iterator](){return this},next(){return {get value(){n++;return 1}}}};let {x:[,a]}={x:it};a===1&&n===1",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn locale_lists_and_options() {
    for stress in [false, true] {
        for source in [
            "new Intl.Locale('und').maximize().toString()==='en-Latn-US'&&new Intl.Locale('und-AQ').minimize().toString()==='en-AQ'",
            "let l=new Intl.Locale('abcdefgh-t-foo-m0-abc-x-foo');l.maximize().toString()==='abcdefgh-t-foo-m0-abc-x-foo'&&l.language==='abcdefgh'",
            "Intl.getCanonicalLocales(['iw','HE','en-us']).join(',')==='he,en-US'",
            "let a=new Intl.Locale('en-us',{calendar:'islamicc',numeric:true});a.toString=()=>{throw 1};Intl.getCanonicalLocales(a)[0]==='en-US-u-ca-islamic-civil-kn'&&a.numeric",
            "let s='';let a={get length(){s+='l';return 3},get 0(){s+='a';return 'fr'},get 2(){s+='b';return 'de'}};Intl.getCanonicalLocales(a).join()==='fr,de'&&s==='lab'",
            "let a=new Intl.Locale('zh-TW-u-ca-gregory');a.maximize().script==='Hant'&&a.minimize().calendar==='gregory'",
            "new Intl.Locale('und').getTextInfo().direction==='ltr'&&new Intl.Locale('abcdefgh').getTextInfo().direction===undefined",
            "new Intl.Locale('ar-Zzzz').getTextInfo().direction===undefined&&new Intl.Locale('pa-PK').getTextInfo().direction==='rtl'",
            "let l=new Intl.Locale('en-US-u-fw-wed');let w=l.getWeekInfo();w.weekend[0]=1;w.firstDay===3&&l.getWeekInfo().weekend.join()==='6,7'",
            "let l=new Intl.Locale('de-DE-u-rg-uszzzz');l.getWeekInfo().firstDay===7",
            "new Intl.Locale('ln').getCollations().join()==='emoji,eor'&&new Intl.Locale('ko').getCollations().join()==='emoji,eor,unihan'",
            "new Intl.Locale('ko-u-co-searchjl').getCollations().join()==='searchjl'",
            "let l=new Intl.Locale('de-AT');l.getCollations()[0]='changed';l.getCollations().join()==='emoji,eor,phonebk'",
            "new Intl.Locale('zh-Hant-TW').getCollations().join()==='emoji,eor,pinyin,stroke,unihan,zhuyin'",
            "new Intl.Locale('und-DE').getCollations().join()==='emoji,eor'&&new Intl.Locale('si').getCollations()[0]==='dict'",
            "new Intl.Locale('en-u-co-true').getCollations()[0]===''&&new Intl.Locale('en-u-co-abcdef').getCollations()[0]==='abcdef'",
            "let l=new Intl.Locale('fr-CA');l.getHourCycles()[0]==='h23'&&new Intl.Locale('en-CA').getHourCycles()[0]==='h12'",
            "let l=new Intl.Locale('en-US-u-ca-buddhist-hc-h24-nu-deva');l.getCalendars().join()==='buddhist'&&l.getHourCycles().join()==='h24'&&l.getNumberingSystems().join()==='deva'",
            "let l=new Intl.Locale('fa-JP-u-rg-thzzzz-sd-inka');l.getCalendars()[0]==='buddhist'&&new Intl.Locale('fa-u-sd-inka').getCalendars().join()==='gregory,indian'",
            "let l=new Intl.Locale('hi-Latn-IN');l.getNumberingSystems().join()==='latn'&&new Intl.Locale('hi-IN').getNumberingSystems().join()==='latn,deva'",
            "new Intl.Locale('und-SA').getNumberingSystems().join()==='latn'&&new Intl.Locale('qfz').getNumberingSystems().join()==='latn'",
            "let l=new Intl.Locale('ar');l.getNumberingSystems()[0]='changed';l.getNumberingSystems()[0]==='latn'",
            "new Intl.Locale('en-u-rg-uszzzz').getTimeZones()===undefined&&new Intl.Locale('en-GB-u-rg-uszzzz').getTimeZones().join()==='Europe/London'",
            "let l=new Intl.Locale('en-US');let zones=l.getTimeZones();zones[0]='changed';l.getTimeZones().length===29&&l.getTimeZones()[0]!=='changed'",
            "new Intl.Locale('is-IS').getTimeZones().join()==='Atlantic/Reykjavik'&&new Intl.Locale('en-001').getTimeZones().length===0",
            "let l=new Intl.Locale('tr');'I'.toLocaleLowerCase(l)==='ı'",
            "try{'I'.toLocaleLowerCase(['tr','en-US-US'])}catch(e){e instanceof RangeError}",
            "let a=[];for(const [k,v] of Object.entries({en:1,fr:2})){a.push(()=>k+v)}a[0]()==='en1'&&a[1]()==='fr2'",
            "let a=[];for(const {tag,canonical=tag} of [{tag:'ab'},{tag:'cd',canonical:'ef'}])a.push(canonical);a.join()==='ab,ef'",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn regexp_nesting_limit() {
    for source in [
        "new RegExp('(a'.repeat(33)+')'.repeat(33))",
        "new RegExp('('.repeat(32)+'[)]'+')'.repeat(32))",
        r"new RegExp('('.repeat(33)+'\\)'.repeat(33)+')'.repeat(33))",
        "new RegExp('['.repeat(33)+']'.repeat(33),'v')",
    ] {
        let mut realm = runtime(false).into_realm();
        assert_eq!(
            realm.evaluate_script(source).unwrap_err().kind(),
            ExceptionKind::Limit
        );
    }
    let mut realm = runtime(false).into_realm();
    assert_eq!(
        realm
            .evaluate_script("new RegExp('(?:[a])'.repeat(60)).test('a'.repeat(60))")
            .unwrap(),
        Boolean(true)
    );
}

#[test]
fn regexp_string_sets() {
    for stress in [false, true] {
        for source in [
            r"/[\q{a|abc|ab}]/v.exec('abc')[0]==='abc'",
            r"/^([\q{a|ab|abc}])bc$/v.exec('abc')[1]==='a'",
            r"/(?<=([\q{b|ab}]))c/v.exec('abc')[1]==='ab'",
            r"/(?<=a([\q{b|ab}]))c/v.exec('abc')[1]==='b'",
            r"/[\q{}]/v.test('')&&/^[\q{abc|}]+$/v.test('')",
            r"/^[\q{ab|a}--a]$/v.test('ab')&&!/^[\q{ab|a}--a]$/v.test('a')",
            r"/^[\q{AB|c}&&\q{ab|d}]$/iv.test('Ab')",
            r"/[^\q{a}]/v.test('b')&&!/[^\q{a}]/v.test('a')",
            r"/[\q{\u{1F600}x|\u{1F600}}]/dv.exec('😀x').indices[0][1]===3",
            r"/^\p{RGI_Emoji}$/v.test('👩🏽‍🚀')&&!/^\p{RGI_Emoji}$/v.test('❤')",
            r"/(?<=\p{RGI_Emoji_Flag_Sequence})!/v.test('🇨🇦!')",
            r"/^(\p{RGI_Emoji})\u{1F3FD}$/v.exec('👩🏽')[1]==='👩'",
            r"/^[\p{RGI_Emoji}--\p{Basic_Emoji}]$/v.test('🇫🇷')&&!/^[\p{RGI_Emoji}--\p{Basic_Emoji}]$/v.test('🚀')",
            r"try{new RegExp('[^\\q{ab}]','v')}catch(e){e instanceof SyntaxError}",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn collator_comparison_and_options() {
    for stress in [false, true] {
        for source in [
            "let a=new Intl.Collator();let b=Intl.Collator.call(a);a!==b&&b instanceof Intl.Collator&&a!==Intl.Collator.call({})",
            "let base=Intl.Collator().resolvedOptions().locale;Intl.Collator(base+'-u-co-invalid').resolvedOptions().locale===base",
            "let c=Intl.Collator('en',{numeric:true});c.compare===c.compare&&c.compare('10','2')>0&&c.resolvedOptions().numeric",
            "let c=new Intl.Collator('de-DE-u-co-phonebk');c.resolvedOptions().locale==='de-DE-u-co-phonebk'&&c.compare('Ä','Ab')>0",
            "let cmp=new Intl.Collator('sv').compare;cmp.call(null,'ä','z')>0&&'ä'.localeCompare('z','sv')>0",
            "new Intl.Collator('en',{sensitivity:'base'}).compare('é','E')===0&&'x-'.localeCompare('x','en',{ignorePunctuation:true})===0",
            "let a=new Intl.Collator('en-US-u-kf-upper-kn',{numeric:false}).resolvedOptions();a.caseFirst==='upper'&&!a.numeric&&a.locale==='en-US-u-kf-upper'",
            "let log='';let o=new Proxy({},{get(t,k){log+=k+';'}});Intl.Collator('de',o);log==='usage;localeMatcher;collation;numeric;caseFirst;sensitivity;ignorePunctuation;'",
            "let a=Intl.Collator.supportedLocalesOf(['zxx','DE-de','de-DE','zh-TW-u-co-stroke']);a.join()==='de-DE,zh-TW-u-co-stroke'",
            "try{new Intl.Collator('de',{collation:'bad_value'})}catch(e){e instanceof RangeError}",
            "let c=new Intl.Collator('fr');let a=c.resolvedOptions();a.usage='other';c.resolvedOptions().usage==='sort'&&c.compare('é','e\\u0301')===0",
            "try{Intl.Collator.prototype.resolvedOptions.call({})}catch(e){e instanceof TypeError}",
            "let c=new Intl.Collator('en');let cmp=c.compare;cmp(3,2)>0&&Object.keys(c).length===0&&Object.getOwnPropertyNames(cmp).join()==='length,name'",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn number_format_precision_locales_and_receivers() {
    for stress in [false, true] {
        for source in [
            "let n=Intl.NumberFormat('en',{style:'currency',currency:'usd',currencySign:'accounting'});n.format(-0.001)==='($0.00)'&&n.formatToParts(-1).map(p=>p.type).join()==='literal,currency,integer,decimal,fraction,literal'",
            "Intl.NumberFormat('en',{style:'currency',currency:'jpy',currencyDisplay:'code'}).format(1234.5)==='JPY\\u00a01,235'",
            "Intl.NumberFormat('zh-TW',{style:'currency',currency:'USD',currencyDisplay:'narrowSymbol'}).format(1)==='$1.00'",
            "let f=Intl.NumberFormat('zh-TW',{notation:'engineering'}).format;f(NaN)==='非數值'&&f(0.000345)==='345E-6'",
            "let f=Intl.NumberFormat('en',{useGrouping:false}).format;f('+.5')==='0.5'&&f('-.5')==='-0.5'&&f('2.e+2')==='200'&&f('0x20000000000001')==='9007199254740993'",
            "let n=new Intl.NumberFormat('en',{useGrouping:false});let f=n.format;f===n.format&&f.call(null,'9007199254740993.25')==='9007199254740993.25'",
            "12345678901234567890n.toLocaleString('en-IN')==='1,23,45,67,89,01,23,45,67,890'",
            "let n=new Intl.NumberFormat('en',{maximumFractionDigits:0,roundingMode:'halfEven'});n.format(2.5)==='2'&&n.format(-3.5)==='-4'",
            "let f=Intl.NumberFormat('en',{maximumFractionDigits:2,minimumFractionDigits:2,roundingIncrement:5}).format;f('1.025')==='1.05'&&f(-0)==='-0.00'",
            "let n=new Intl.NumberFormat('de',{style:'percent',minimumFractionDigits:1});let a=n.formatToParts(-12.345);a.map(p=>p.type).join()==='minusSign,integer,group,integer,decimal,fraction,literal,percentSign'&&a.map(p=>p.value).join('')===n.format(-12.345)",
            "let n=new Intl.NumberFormat('en',{notation:'scientific',maximumFractionDigits:1});n.format(9.99)==='1E1'",
            "try{Intl.NumberFormat.prototype.formatToParts.call({},1)}catch(e){e instanceof TypeError}",
            "try{Number.prototype.toLocaleString.call(2n)}catch(e){e instanceof TypeError}",
            "try{new Intl.NumberFormat('en',{minimumFractionDigits:4,maximumFractionDigits:2})}catch(e){e instanceof RangeError}",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn localized_units_follow_rounded_values() {
    for stress in [false, true] {
        for source in [
            "let n=Intl.NumberFormat('en',{style:'unit',unit:'meter',unitDisplay:'long',maximumFractionDigits:0});n.format(1.2)==='1 meter'&&n.format(-2)==='-2 meters'",
            "let n=Intl.NumberFormat('en',{style:'unit',unit:'meter',unitDisplay:'long',minimumFractionDigits:1});n.format(1)==='1.0 meters'",
            "let n=Intl.NumberFormat('en',{style:'unit',unit:'byte-per-second',unitDisplay:'long'});n.format(1)==='1 byte per second'&&n.format(4)==='4 bytes per second'",
            "let n=Intl.NumberFormat('en',{style:'unit',unit:'acre-per-acre',unitDisplay:'long'});n.format(3)==='3 acres per acre'",
            "let n=Intl.NumberFormat('zh-TW',{style:'unit',unit:'kilometer-per-hour',unitDisplay:'long'});let a=n.formatToParts(-1);a[0].type==='unit'&&a[0].value==='每小時'&&a.map(p=>p.value).join('')===n.format(-1)",
            "let n=Intl.NumberFormat('ru',{style:'unit',unit:'day',unitDisplay:'long'});n.format(2)==='2 дня'&&n.format(5)==='5 дней'",
            "let n=Intl.NumberFormat('en',{style:'unit',unit:'percent'});n.format(2)==='2%'&&n.formatToParts(2)[1].type==='unit'",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn compact_notation_scales_and_carries() {
    for stress in [false, true] {
        for source in [
            "let n=Intl.NumberFormat('en',{notation:'compact'});n.format(999500)==='1M'&&n.format(999.9)==='1K'&&n.format(0.0159)==='0.016'",
            "let n=Intl.NumberFormat('de',{notation:'compact',compactDisplay:'long'});n.format(1e6)==='1 Million'&&n.format(2e6)==='2 Millionen'",
            "let n=Intl.NumberFormat('ja',{notation:'compact'});n.format(10000)==='1万'&&n.format(1e8)==='1億'",
            "let n=Intl.NumberFormat('en-IN',{notation:'compact'});n.format(123456)==='1.2L'&&n.format(1e7)==='1Cr'",
            "let n=Intl.NumberFormat('en',{notation:'compact',style:'percent'});n.format(25)==='2.5K%'",
            "let n=Intl.NumberFormat('fr',{notation:'compact',compactDisplay:'long'});n.format(1000)==='mille'",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn number_range_conversion_parts_and_legacy_receivers() {
    for stress in [false, true] {
        for source in [
            r#"let n=Intl.NumberFormat('en-US',{style:'currency',currency:'USD',maximumFractionDigits:0});
            let a=n.formatRangeToParts(3,5);
            function valid(p) {
                return Object.getPrototypeOf(p)===Object.prototype&&['value','type','source'].every(k=>{
                    let d=Object.getOwnPropertyDescriptor(p,k);
                    return d.writable&&d.enumerable&&d.configurable;
                });
            }
            let describe=p=>[p.type,p.value,p.source].join(':');
            a.every(valid)&&a.map(describe).join('|')==='currency:$:startRange|integer:3:startRange|literal: – :shared|currency:$:endRange|integer:5:endRange'
            &&[[1,1],[2.999,3.001]].every(pair=>{
                let b=n.formatRangeToParts(...pair);
                return b.every(valid)&&b.map(describe).join('|')==='approximatelySign:~:shared|currency:$:shared|integer:'+Math.round(pair[0])+':shared';
            })"#,
            "let n=Intl.NumberFormat('en');n.formatRange('9007199254740992','9007199254740993')==='9,007,199,254,740,992–9,007,199,254,740,993'",
            "let n=Intl.NumberFormat('en',{maximumFractionDigits:0});let a=n.formatRangeToParts(1.1,1.2);a.length===2&&a[0].type==='approximatelySign'&&a.every(p=>p.source==='shared')",
            "let n=Intl.NumberFormat('pt-PT',{style:'currency',currency:'EUR',maximumFractionDigits:0});let a=n.formatRangeToParts(3,5);a.map(p=>p.source).join()==='startRange,shared,endRange,shared,shared'&&a.map(p=>p.value).join('')===n.formatRange(3,5)",
            "let calls='';let n=Intl.NumberFormat();try{n.formatRange({valueOf(){calls+='a';return NaN}},{valueOf(){calls+='b';throw 1}})}catch(e){e===1&&calls==='ab'}",
            "let called=false;try{Intl.NumberFormat().formatRange({valueOf(){called=true}},undefined)}catch(e){e instanceof TypeError&&!called}",
            "let n=Intl.NumberFormat('en');let o=Object.create(Intl.NumberFormat.prototype);Intl.NumberFormat.call(o,'de');o.format(1.5)==='1,5'&&o.resolvedOptions().locale==='de'&&Object.getOwnPropertySymbols(o).length===1&&Symbol.IntlLegacyConstructedSymbol===undefined",
            "let o=Object.create(Intl.NumberFormat.prototype);Intl.NumberFormat.call(o,'en');try{o.formatRange(1,2)}catch(e){e instanceof TypeError}",
            "let o=Object.create(Intl.NumberFormat.prototype);Intl.NumberFormat.call(o,'en');try{Intl.NumberFormat.call(o,'de')}catch(e){e instanceof TypeError&&o.format(1.5)==='1.5'}",
            "let reads=[];new Intl.NumberFormat('en',new Proxy({},{get(t,k){reads.push(k)}}));reads.join()==='localeMatcher,numberingSystem,style,currency,currencyDisplay,currencySign,unit,unitDisplay,notation,minimumIntegerDigits,minimumFractionDigits,maximumFractionDigits,minimumSignificantDigits,maximumSignificantDigits,roundingIncrement,roundingMode,roundingPriority,trailingZeroDisplay,compactDisplay,useGrouping,signDisplay'",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn localized_currency_names() {
    for stress in [false, true] {
        for source in [
            "let n=Intl.NumberFormat('en',{style:'currency',currency:'USD',currencyDisplay:'name'});n.format(1)==='1.00 US dollars'&&n.format(-2)==='-2.00 US dollars'",
            "let n=Intl.NumberFormat('en',{style:'currency',currency:'USD',currencyDisplay:'name',maximumFractionDigits:0});n.format(1.2)==='1 US dollar'&&n.format(1.8)==='2 US dollars'",
            "let n=Intl.NumberFormat('ja',{style:'currency',currency:'USD',currencyDisplay:'name'});n.format(1)==='1.00米ドル'&&n.formatToParts(1).map(p=>p.type).join()==='integer,decimal,fraction,currency'",
            "let n=Intl.NumberFormat('ru',{style:'currency',currency:'USD',currencyDisplay:'name',maximumFractionDigits:0});n.format(2)==='2 доллара США'&&n.format(5)==='5 долларов США'",
            "Intl.NumberFormat('en',{style:'currency',currency:'zzz',currencyDisplay:'name'}).format(2)==='2.00 ZZZ'",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn plural_selection_and_option_order() {
    for stress in [false, true] {
        let mut realm = runtime(stress).into_realm();
        assert_eq!(realm.evaluate_script("['ar','en','fa','fr','gv','ko','sl'].map(l=>new Intl.PluralRules(l).resolvedOptions().pluralCategories.join()).join('|')").unwrap(),ScriptValue::String("zero,one,two,few,many,other|one,other|one,other|one,many,other|one,two,few,many,other|other|one,two,few,other".into()));
        for source in [
            "let p=new Intl.PluralRules('en',{type:'ordinal'});[1,2,3,4,11,21].map(x=>p.select(x)).join()==='one,two,few,other,other,one'",
            "let p=new Intl.PluralRules('en',{maximumFractionDigits:0});p.selectRange(0.9,1.1)==='one'&&p.selectRange(1,2)==='other'",
            "let p=new Intl.PluralRules('ru');p.select('9007199254741001')==='one'&&p.select(9007199254741001n)==='one'",
            "let p=new Intl.PluralRules('fr',{notation:'compact'});p.select(1500000)==='many'",
            "let p=new Intl.PluralRules('en',{minimumFractionDigits:1});p.select(1)==='other'",
            "let p=new Intl.PluralRules('en',{minimumFractionDigits:1,trailingZeroDisplay:'stripIfInteger'});p.select(1)==='one'",
            "let reads=[];new Intl.PluralRules('en',new Proxy({},{get(t,k){reads.push(k)}}));reads.join()==='localeMatcher,type,notation,compactDisplay,minimumIntegerDigits,minimumFractionDigits,maximumFractionDigits,minimumSignificantDigits,maximumSignificantDigits,roundingIncrement,roundingMode,roundingPriority,trailingZeroDisplay'",
            "try{Intl.PluralRules.call(new Intl.Collator())}catch(e){e instanceof TypeError}",
            "let a=new Intl.PluralRules('fr');let x=a.resolvedOptions();x.pluralCategories.pop();a.resolvedOptions().pluralCategories.length===3",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn list_patterns_and_iterator_close() {
    for stress in [false, true] {
        for source in [
            "let f=new Intl.ListFormat('es');f.format(['a','Ibiza'])==='a e Ibiza'&&f.format(['a','hielo'])==='a y hielo'",
            "new Intl.ListFormat('es',{type:'disjunction'}).format(['a','8'])==='a u 8'",
            "new Intl.ListFormat('he').format(['א','b'])==='א ו-b'",
            "let f=new Intl.ListFormat('mi',{type:'disjunction'});f.format(['a','b'])==='a, b rānei'&&f.formatToParts(['a','b','c'])[5].value===' rānei'",
            r"let f=new Intl.ListFormat('en');f.format(['\ud800','\udfff'])==='\ud800 and \udfff'&&f.formatToParts(['\udfff'])[0].value==='\udfff'",
            "let reads=[];new Intl.ListFormat('en',new Proxy({},{get(t,k){reads.push(k)}}));reads.join()==='localeMatcher,type,style'",
            "let closed=0;let iter={[Symbol.iterator](){return this},next(){return {value:1}},return(){closed++;throw 42}};try{new Intl.ListFormat().format(iter)}catch(e){closed===1&&e instanceof TypeError}",
            "let closed=0;let iter={[Symbol.iterator](){return this},next(){throw 42},return(){closed++}};try{new Intl.ListFormat().formatToParts(iter)}catch(e){closed===0&&e===42}",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn relative_time_direction_digits_and_coercion() {
    for stress in [false, true] {
        for source in [
            "let f=new Intl.RelativeTimeFormat('en');f.format(-0,'days')==='0 days ago'&&f.format(0,'days')==='in 0 days'",
            "let f=new Intl.RelativeTimeFormat('en',{numeric:'auto'});f.format(-1,'day')==='yesterday'&&f.format(-1.0001,'days')==='1 day ago'",
            "let f=new Intl.RelativeTimeFormat('en');let p=f.formatToParts(1234.5,'weeks');p.map(x=>x.value).join('')==='in 1,234.5 weeks'&&p.every(x=>x.type==='literal'?!('unit' in x):x.unit==='week')",
            "let f=new Intl.RelativeTimeFormat('ar');let p=f.formatToParts(1,'year');p.length===1&&p[0].type==='literal'&&p[0].value==='خلال سنة واحدة'",
            "let reads=[];new Intl.RelativeTimeFormat('en',new Proxy({},{get(t,k){reads.push(k)}}));reads.join()==='localeMatcher,numberingSystem,style,numeric'",
            "let f=new Intl.RelativeTimeFormat('en');let order='';try{f.format({valueOf(){order+='n';return Infinity}},{toString(){order+='u';throw 42}})}catch(e){order==='nu'&&e===42}",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn segment_boundaries_and_independent_cursors() {
    for stress in [false, true] {
        for source in [
            r"let s=new Intl.Segmenter('en').segment('a\u0301👩‍🔬\ud800');s.containing(1).segment==='a\u0301'&&s.containing(5).index===2&&s.containing(7).segment==='\ud800'&&s.containing(8)===undefined",
            "let s=new Intl.Segmenter('en',{granularity:'word'}).segment('abc 123!');s.containing(0).isWordLike&&!s.containing(3).isWordLike&&s.containing(5).isWordLike&&!s.containing(7).isWordLike",
            "let s=new Intl.Segmenter('en',{granularity:'sentence'}).segment('Hello. Bye.');let a=s[Symbol.iterator](),b=s[Symbol.iterator]();a.next().value.segment==='Hello. '&&a.next().value.index===7&&s.containing(7).segment==='Bye.'&&b.next().value.index===0&&a.next().done&&a.next().done",
            "let s=new Intl.Segmenter().segment('');s.containing()===undefined&&s[Symbol.iterator]().next().done",
            "let s=new Intl.Segmenter().segment('abc');let it=s[Symbol.iterator]();Object.prototype.toString.call(it)==='[object Segmenter String Iterator]'&&it[Symbol.iterator]()===it&&s.containing(NaN).index===0&&s.containing(-0.7).index===0",
            "let s=new Intl.Segmenter().segment('abc');let first=s.containing(0);first.segment='xyz';s.containing(0).segment==='a'",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn dynamic_functions_use_global_scope_and_validate_delimiters() {
    for stress in [false, true] {
        for source in [
            "let f=new Function();f.name==='anonymous'&&f.length===0&&f()===undefined&&new f() instanceof f",
            "let x=5;function g(x){return Function('a','b=1','return a+b+x')};let f=g(8);f(3)===9&&f.length===1&&typeof anonymous==='undefined'",
            "let f=Function('x','return x+1');f(3)===4",
            "let log='';try{Function({toString(){log+='a';return 'x'}},{toString(){log+='b';return 'return )'}})}catch(e){log==='ab'&&e instanceof SyntaxError}",
            "try{Function('a/*','*/return 1')}catch(e){e instanceof SyntaxError}",
            "let x=0;try{Function('} x=1; function q(){')}catch(e){e instanceof SyntaxError&&x===0}",
            "let C=new Function();let p={};C.prototype=p;let f=Reflect.construct(Function,['return 7'],C);Object.getPrototypeOf(f)===p&&f()===7",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn duration_clock_and_exact_subseconds() {
    for stress in [false, true] {
        for source in [
            "let d=new Intl.DurationFormat('en',{style:'digital'});let p=d.formatToParts('PT7H8M9.123456789S');p.map(x=>x.value).join('')==='7:08:09.123456789'&&p.map(x=>x.unit).join()==='hour,,minute,,second,second,second'&&d.formatToParts.length===1",
            "['long','short','narrow','digital'].every(style=>{let f=new Intl.DurationFormat('en',{style});let v={years:2,hours:1,seconds:4};return f.formatToParts(v).map(p=>p.value).join('')===f.format(v)})",
            "let d=new Intl.DurationFormat('en',{style:'digital'});try{d.format({seconds:9007199254740991,nanoseconds:1000000000})}catch(e){e instanceof RangeError}",
            "let d=new Intl.DurationFormat('en',{style:'digital'});d.format('PT1.5H')==='1:30:00'&&d.format('-PT0,000000001S')==='-0:00:00.000000001'",
            "let d=new Intl.DurationFormat('en',{style:'digital',fractionalDigits:3});d.format({seconds:1,milliseconds:2,microseconds:999})==='0:00:01.002'",
            "let d=new Intl.DurationFormat('fi',{style:'digital'});d.format({hours:2,seconds:3})==='2.00.03'",
            "let d=new Intl.DurationFormat('en',{style:'digital'});d.format({nanoseconds:9007199254740992})==='0:00:9007199.254740992'",
            "let d=new Intl.DurationFormat('en');['P','PT','P1DT','P1M1Y','PT1S2S','PT1.5H2M','PT1.0000000000S','P1.2D'].every(s=>{try{d.format(s)}catch(e){return e instanceof RangeError}})",
            "let a=[];new Intl.DurationFormat('en',new Proxy({},{get(t,k){a.push(k)}}));a.join()==='localeMatcher,numberingSystem,style,years,yearsDisplay,months,monthsDisplay,weeks,weeksDisplay,days,daysDisplay,hours,hoursDisplay,minutes,minutesDisplay,seconds,secondsDisplay,milliseconds,millisecondsDisplay,microseconds,microsecondsDisplay,nanoseconds,nanosecondsDisplay,fractionalDigits'",
            "let a=[];new Intl.DurationFormat('en').format(new Proxy({days:1},{get(t,k){a.push(k);return t[k]}}));a.join()==='days,hours,microseconds,milliseconds,minutes,months,nanoseconds,seconds,weeks,years'",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn display_names_localization_and_fallback() {
    for stress in [false, true] {
        for source in [
            "let f=Intl.DisplayNames.prototype.resolvedOptions;[{},Intl,Intl.DisplayNames,Intl.DisplayNames.prototype,new Intl.NumberFormat()].every(obj=>{try{f.call(obj)}catch(e){return e instanceof TypeError}})",
            "let d=new Intl.DisplayNames('en',{type:'language'});d.of('en-US')==='American English'&&d.of('fr')==='French'",
            "let d=new Intl.DisplayNames('en',{type:'language',languageDisplay:'standard'});d.of('en-US')==='English (United States)'&&d.of('de-Latn-DE')==='German (Latin, Germany)'",
            "let d=new Intl.DisplayNames('fr',{type:'region'});d.of('de')==='Allemagne'",
            "let d=new Intl.DisplayNames('en',{type:'script'});d.of('lATN')==='Latin'",
            "let d=new Intl.DisplayNames('en',{type:'currency',fallback:'none'});d.of('usd')==='US Dollar'&&d.of('ZZZ')===undefined",
            "let d=new Intl.DisplayNames('en',{type:'calendar'});d.of('gregory')==='Gregorian Calendar'&&d.of('FOO')==='foo'",
            "let d=new Intl.DisplayNames('en',{type:'dateTimeField'});d.of('weekOfYear')==='week'&&d.of('timeZoneName')==='time zone'",
            "let reads=[];new Intl.DisplayNames('en',new Proxy({type:'script'},{get(t,k){reads.push(k);return t[k]}}));reads.join()==='localeMatcher,style,type,fallback,languageDisplay'",
            "let d=new Intl.DisplayNames('en',{type:'currency'});try{d.of('AB3')}catch(e){e instanceof RangeError}",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn localized_dates_preserve_offsets_fields_and_range_sources() {
    for stress in [false, true] {
        for source in [
            "let d=new Intl.DateTimeFormat('en',{timeZone:'aMERica/New_York',hour:'numeric',minute:'numeric',hourCycle:'h23'});let f=d.format; f===d.format && f(Date.UTC(2024,2,10,6,59))==='01:59' && f(Date.UTC(2024,2,10,7))==='03:00'",
            "let d=new Intl.DateTimeFormat('en',{hour:'numeric',hourCycle:'h24'});d.format(0)==='24' && d.formatRangeToParts(0,3600000).some(p=>p.type==='hour'&&p.value==='01'&&p.source==='endRange')",
            "let d=new Intl.DateTimeFormat('en',{year:'numeric',month:'short',day:'numeric'});let parts=d.formatRangeToParts(0,86400000);parts.map(p=>p.value).join('')===d.formatRange(0,86400000)&&parts.filter(p=>p.type==='day').map(p=>p.source).join()==='startRange,endRange'&&parts.filter(p=>p.type==='year').every(p=>p.source==='shared')",
            "new Date(0).toLocaleDateString('en-US',{timeZone:'-0330'})==='12/31/1969'",
            "let d=new Intl.DateTimeFormat('en',{month:'narrow'});d.format(0)==='J'",
            "let d=new Intl.DateTimeFormat('en',{dayPeriod:'long'});d.format(43200000)==='noon'&&d.format(43201000)==='in the afternoon'",
            "let d=new Intl.DateTimeFormat('en',{year:'numeric',timeZone:'+23:59'});d.format(8640000000000000).includes('275760')",
            "let f=new Intl.DateTimeFormat('en-US',{timeZone:'America/New_York'});let i=new Temporal.Instant(0n);let s=f.format(i);f.format(new Temporal.PlainDate(1970,1,1))==='1/1/1970'&&f.format(i)===s&&f.format(0)==='12/31/1969'&&f.formatToParts(i).some(p=>p.type==='hour')",
            "let d=new Intl.DateTimeFormat('en',{calendar:'islamicc'});d.resolvedOptions().calendar==='islamic-civil'",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn disposable_stack_roots_reentry_and_suppression() {
    for stress in [false, true] {
        for source in [
            "let p=DisposableStack.prototype;[p.use,p.adopt,p.move,p.defer,p.dispose,Object.getOwnPropertyDescriptor(p,'disposed').get].every(f=>[{'[[DisposableState]]':{}},p,DisposableStack,new Proxy(new DisposableStack(),{}),Object.create(p)].every(x=>{try{f.call(x,()=>{},()=>{})}catch(e){return e instanceof TypeError}}))",
            "let s=new DisposableStack(),i=[1].values(),n=0;s.use(i);i.return=function(){if(this===i)n++;return 3};s.dispose();n===1",
            "let i=[].values(),d=i[Symbol.dispose];try{d.call({return:42})}catch(e){e instanceof TypeError}",
            "let s=new DisposableStack(),a={},b={},c={};s.defer(()=>{throw a});s.defer(()=>{throw b});s.defer(()=>{throw c});let E=SuppressedError;SuppressedError=null;try{s.dispose()}catch(e){s.disposed&&e instanceof E&&e.error===a&&e.suppressed instanceof E&&e.suppressed.error===b&&e.suppressed.suppressed===c&&!Object.hasOwn(e,'message')}",
            "let s=new DisposableStack(),a={};s.defer(()=>{throw a});try{s.dispose()}catch(e){s.disposed&&e===a}",
            "let s=new DisposableStack(),a=[];s.adopt({x:17},function(v){'use strict';a.push(this===undefined,v.x)});s.defer(()=>{s.dispose();a.push(s.disposed);null.foo});try{s.dispose()}catch(e){e instanceof TypeError&&a.join()==='true,true,17'}",
            "let s=new DisposableStack(),a=0,m;s.use({get [Symbol.dispose](){m=s.move();return function(){a++}}});m.dispose();s.disposed&&m.disposed&&a===1",
            "let s=new DisposableStack(),a=0;s.use({get [Symbol.dispose](){s.dispose();return ()=>a++}});s.dispose();s.disposed&&a===0",
            "let s=new DisposableStack(),a=[];s.use({x:1,[Symbol.dispose](){a.push(this.x)}});s.adopt({x:2},r=>a.push(r.x));s.defer(()=>a.push(3));let t=s.move();t[Symbol.dispose]();s.dispose();a.join()==='3,2,1'",
            "let s=new DisposableStack();Object.setPrototypeOf(s,{});let moved=DisposableStack.prototype.move.call(s);Object.getPrototypeOf(moved)===DisposableStack.prototype&&!moved.disposed",
            "let s=new DisposableStack();s.dispose();try{s.adopt(null,null)}catch(e){e instanceof ReferenceError}",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn using_declarations_unwind_on_scope_exit() {
    for stress in [false, true] {
        for source in [
            "let a=[];function f(){using r={[Symbol.dispose](){a.push(2)}};a.push(1);return {v:3}}a.push(f().v);a.join()==='1,2,3'",
            "let x={},y={};try{using r={[Symbol.dispose](){throw x}};throw y}catch(e){e instanceof SuppressedError&&e.error===x&&e.suppressed===y}",
            "let e={},a=[];try{using r={[Symbol.dispose](){a.push(1)}},s={get [Symbol.dispose](){throw e}}}catch(x){a.length===1&&x===e}",
            "let a=[];for(using r={[Symbol.dispose](){a.push('end')}};a.length<3;){a.push(a.length);if(a.length===1)continue;break}a.join()==='0,1,end'",
            "let a=[];function r(n){return {[Symbol.dispose](){a.push(n)}}}for(using x of [r(1),r(2)]){a.push(0);continue}a.join()==='0,1,0,2'",
            "let a=[];let iter={[Symbol.iterator](){return this},next(){return {value:{[Symbol.dispose](){a.push(1)}}}},return(){a.push(2);return {}}};for(using x of iter){break}a.join()==='1,2'",
            "let a=[];let iter={[Symbol.iterator](){return this},next(){return {value:1}},return(){a.push(1);return {}}};try{for(using x of iter){a.push(0)}}catch(e){e instanceof TypeError&&a.join()==='1'}",
            "let a=[];try{using x={[Symbol.dispose](){a.push(1)}};x=null}catch(e){a.push(e instanceof TypeError)}a.join()==='1,true'",
            "try{x;using x=null}catch(e){e instanceof ReferenceError}",
            "try{using x=x}catch(e){e instanceof ReferenceError}",
            "let a=[];try{using r={[Symbol.dispose](){a.push(1)}};null.foo}catch(e){a.push(e instanceof TypeError)}finally{a.push(3)}a.join()==='1,true,3'",
            "let n=0;{using x=new DisposableStack();x.defer(()=>n++)}n===1",
            "let a=[];{using x={[Symbol.dispose](){a.push(1)}};for(let i=0;i<2;i++){}a.push(2)}a.join()==='2,1'",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn iterator_consumers_cache_next_and_close_on_early_exit() {
    for stress in [false, true] {
        for source in [
            "let i=[1].values(); Iterator.from(i)===i&&Object.getPrototypeOf(Object.getPrototypeOf(i))===Iterator.prototype",
            "let i=Iterator.from({next(){return {done:true}}});Object.getPrototypeOf(Object.getPrototypeOf(i))===Iterator.prototype&&i.return().done",
            "let o={n:0,next(){delete this.next;return {value:this.n++,done:this.n>4}}};Iterator.prototype.toArray.call(o).join()==='0,1,2,3'",
            "let n=0,o={get next(){n++;return ()=>({done:true})}};let i=Iterator.from(o);o.return=()=>42;i.next().done&&n===1&&i.return()===42",
            "let i=Iterator.from(new Proxy({next(){return {value:3}}},{getPrototypeOf(t){delete t.next;return null}}));i.next().value===3",
            "let i=Iterator.from('a😀b');i.toArray().join('|')==='a|😀|b'",
            "let a=[],o={get next(){a.push('next');return ()=>({done:true})},return(){a.push('return');return {}}};try{Iterator.prototype.every.call(o,null)}catch(e){e instanceof TypeError&&a.join()==='return'}",
            "let n=0,o={next(){return {value:{n:++n}}},return(){n+=10;return {}}};let r=Iterator.prototype.find.call(o,(x,i)=>i===1);r.n===2&&n===12",
            "let x={},o={next(){return {value:1}},return(){throw 3}};try{Iterator.prototype.forEach.call(o,()=>{throw x})}catch(e){e===x}",
            "let a=[],o={next(){throw 1},return(){a.push(2)}};try{Iterator.prototype.some.call(o,()=>true)}catch(e){a.length===0&&e===1}",
            "let a=[],o={next(){return {value:1}},return(){a.push(1);return 0}};try{Iterator.prototype.every.call(o,()=>false)}catch(e){e instanceof TypeError&&a.length===1}",
            "let a=[];let r=[1,2,3].values().reduce((acc,v,i)=>{a.push(i);return {v:(acc.v||acc)+v}});r.v===6&&a.join()==='1,2'",
            "let a=[];[1,2].values().forEach(function(v,i){'use strict';a.push(v,i,this===undefined)});a.join()==='1,0,true,2,1,true'",
            "let p=Object.create(Iterator.prototype);p.constructor=1;p[Symbol.toStringTag]='X';Object.hasOwn(p,'constructor')&&p.constructor===1&&Object.prototype.toString.call(p)==='[object X]'",
            "let f=function(){};let obj=Reflect.construct(Iterator,[],f);Object.getPrototypeOf(obj)===f.prototype",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn assignment_pattern_references_and_object_rest() {
    for stress in [false, true] {
        for source in [
            "let a=[];try{try{throw {get x(){throw 3}}}catch({x}){a.push(0)}finally{a.push(1)}}catch(e){a.push(e)}a.join()==='1,3'",
            "let a=[];try{throw {x:[1,2],y:3}}catch({x:[b,...rest],...r}){a.push(b,rest[0],r.y)}a.join()==='1,2,3'",
            "let b=7;try{try{throw {}}catch({a=b,b}){}}catch(e){e instanceof ReferenceError}",
            "let x,y,r;let s=Symbol();let obj={[s]:3,a:1,b:2};let result=({a:x,[s]:y,...r}=obj);result===obj&&x===1&&y===3&&r.b===2&&Reflect.ownKeys(r).length===1",
            "let s=Symbol();let {[1+2]:x,...r}={3:1,a:2,[s]:3};x===1&&r.a===2&&r[s]===3",
            "let x,y;[x=()=>2,{a:y=3}]=[undefined,{}];x.name==='x'&&x()===2&&y===3",
            "let a=[],x;for({v:x} of [{v:3},{v:4}])a.push(x);a.join()==='3,4'",
            "let a=[],x;[x,...a]=new Set([3,2,1]);x===3&&a.join()==='2,1'",
            "let o={},a=[],key={toString(){a.push('key');return 'v'}};({x:o[key]=a.push('default')}={get x(){a.push('get')}});o.v===2&&a.join()==='get,default,key'",
            "let a=[],o={[Symbol.iterator](){return this},next(){return {done:false}},return(){a.push(1);throw 4}};let x;try{[x=(()=>{throw {v:3}})()]=o}catch(e){e.v===3&&a.join()==='1'}",
            "let x=1,o={x:2,f(){return this.x},[Symbol.unscopables]:{x:true}};let a;with(o){a=()=>[x,f()]};a().join()==='1,2'",
            "let values=3,y;with([]){y=values}y===3",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn lazy_iterator_state_and_close_order() {
    for stress in [false, true] {
        for source in [
            "let n=0,i=[2,3,5,7].values().map((x,j)=>{n++;return x+j}).filter(x=>x>3).take(1);n===0&&i.next().value===4&&n===2&&i.next().done&&n===2",
            "let i=[1].values().map(x=>{try{i.return()}catch(e){return e instanceof TypeError}});i.next().value&&i.next().done",
            "let i=[1].values().map(x=>i.next()),ok=false;try{i.next()}catch(e){ok=e instanceof TypeError}ok&&i.next().done",
            "let n=0,i=Iterator.from({next(){return ++n===1?{get value(){throw 1}}:{value:n}}}).drop(1);i.next().value===2",
            "let a=[],it=n=>({next(){return {value:1}},return(){a.push(n);throw n}});let i=Iterator.from(it(1)).flatMap(()=>it(2));i.next();try{i.return()}catch(e){e===2&&a.join()==='2,1'&&i.next().done}",
            "let x=[1,2].values().flatMap(x=>[{x},{x:x+2}]);x.map(v=>v.x).join()==='1,3,2,4'",
            "let w=[{x:1},{x:2},{x:3}].values().windows(2,'allow-partial').toArray();w.length===2&&w[0]!==w[1]&&w[0][1]===w[1][0]&&w[1][1].x===3",
            "let i=[1,2].values().windows(4294967295,'allow-partial');i.next().value.join()==='1,2'&&i.next().done",
            "let n=0,i=Iterator.from({next(){return ++n===2?{done:true}:{value:n}}}).chunks(3);i.next().value.join()==='1'&&i.next().done&&n===2",
            "let a=[],o={get [Symbol.iterator](){a.push(1);return ()=>{a.push(2);return [3].values()}}};let i=Iterator.concat([0],o);i.next().value===0&&a.join()==='1'&&i.next().value===3&&a.join()==='1,2'",
            "let a=[],o=n=>({next(){return {value:n}},return(){a.push(n);return {}}});let i=Iterator.zip([o(1),[],o(2)]);i.next().done&&a.join()==='2,1'",
            "let i=Iterator.zip([[1,2],[3]],{mode:'longest',padding:[0,{x:5}]});i.next().value.join()==='1,3'&&i.next().value[1].x===5&&i.next().done",
            "let k=Symbol(),i=Iterator.zipKeyed({[k]:[1],a:[2,3],b:undefined},{mode:'longest',padding:{[k]:4}});let x=i.next().value,y=i.next().value;Object.getPrototypeOf(x)===null&&x[k]===1&&y[k]===4&&y.a===3&&!('b' in y)&&i.next().done",
            "let i=Iterator.zip([[],{next(){return {get value(){throw 3}}}}],{mode:'strict'});try{i.next()}catch(e){e instanceof TypeError&&i.next().done}",
            "let i=Iterator.zipKeyed({a:[1],b:[2]},{mode:'strict'});i.next().value.b===2&&i.next().done",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}
#[test]
fn class_construction_and_method_receivers() {
    for stress in [false, true] {
        for source in [
            "class C extends Object {} let c=new C({x:1});c instanceof C&&c.x===undefined",
            "class C extends Array {} let c=new C(3,4);c instanceof C&&Array.isArray(c)&&c.join()==='3,4'",
            "class C extends Map{set(k,v){return super.set(k,v+1)}}let c=new C([['a',1]]);c instanceof C&&c.get('a')===2",
            "let o={__proto__:{x:2},m(){return super.x}};o.m()===2&&o.m.name==='m'&&!('prototype' in o.m)",
            "class C {} let c=new C(); c instanceof C&&C.name==='C'&&C.length===0&&C.prototype.constructor===C",
            "let C=class{static label=this.name};let D=class{static name(){return 1}};C.label==='C'&&D.name()===1",
            "let C=class {};C.name==='C'&&new C() instanceof C",
            "let C=class A { me(){return A} };let D=C;C=0;new D().me()===D&&typeof A==='undefined'",
            "let ok=false;try{class C extends C{}}catch(e){ok=e instanceof ReferenceError}ok",
            "class C{constructor(a,b=2){this.v=a+b}}let x=new C(4);C.length===1&&x.v===6",
            "class A{constructor(x){this.x=x;this.n=new.target}}class B extends A{}let b=new B(7);b.n===B&&b.x===7&&b instanceof B&&b instanceof A",
            "class A{constructor(x){this.x=x}}class B extends A{constructor(x){let f=()=>this;super(x);this.same=f()===this}}let b=new B(7);b.x===7&&b.same",
            "class C extends Iterator{constructor(){super();this.n=1}next(){return {value:this.n++,done:this.n>4}}}new C().map(x=>x*2).join()==='2,4,6'",
            "class C extends Error{} let e=new C('oops');e instanceof Error&&e instanceof C&&e.message==='oops'",
            "class A{get x(){return this.y}set x(v){this.y=v}m(){return this.y*2}}class B extends A{test(){super.x=4;return super.x+super.m()}}new B().test()===12",
            "class A { static f(){return this.n} } class B extends A{static n=3;static g(){return super.f()}}B.g()===3",
            "class A {x=1;constructor(v=this.x){this.y=v}}class B extends A{z=this.y+1;constructor(){super();this.w=this.z}}let b=new B();b.w===2",
            "let a=[];class A{static x=A.f();static {let y=3;this.z=y}static f(){return 2}[a.push(1)]=a.push(2)}a.join()==='1'&&new A()[1]===2&&A.x===2&&A.z===3",
            "let k=Symbol('x');class A{[k](){return 1}}new A()[k]()===1&&A.prototype[k].name==='[x]'&&!Object.getOwnPropertyDescriptor(A.prototype,k).enumerable",
            "class A{m(){}}let f=A.prototype.m;try{new f()}catch(e){e instanceof TypeError&&!('prototype' in f)}",
            "class A{}try{A()}catch(e){e instanceof TypeError}",
            "class A extends Object{constructor(){this.x=1;super()}}try{new A()}catch(e){e instanceof ReferenceError}",
            "class A extends Object{constructor(){super();super()}}try{new A()}catch(e){e instanceof ReferenceError}",
            "class A extends Object{constructor(){return 2}}try{new A()}catch(e){e instanceof TypeError}",
            "class A extends Object{constructor(){}}try{new A()}catch(e){e instanceof ReferenceError}",
            "class A extends null{constructor(){return {a:1}}}new A().a===1&&Object.getPrototypeOf(A.prototype)===null",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn number_digit_rounding_and_receivers() {
    for stress in [false, true] {
        for source in [
            "(2.5).toFixed(0)==='3'&&(-2.5).toFixed()==='-3'&&(2.55).toFixed(1)==='2.5'",
            "(9.99).toFixed(1)==='10.0'&&(9.99).toPrecision(2)==='10'&&(9.99).toExponential(1)==='1.0e+1'",
            "(0.000001).toPrecision(2)==='0.0000010'&&(0.0000001).toPrecision(2)==='1.0e-7'",
            "(5e-324).toExponential()==='5e-324'&&(5e-324).toPrecision(4)==='4.941e-324'",
            "(1e21).toFixed(2)==='1e+21'&&(-0).toFixed(2)==='0.00'&&(-0.01).toFixed(1)==='-0.0'",
            "class N extends Number{}let n=new N(42);n.toPrecision(4)==='42.00'&&n.toExponential()==='4.2e+1'",
            "let n=0;try{Number.prototype.toFixed.call({}, {valueOf(){n++}})}catch(e){n===0&&e instanceof TypeError}",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn buffer_species_can_change_the_source() {
    for stress in [false, true] {
        for source in [
            "class A extends ArrayBuffer{}let b=new A(4),c=b.slice(1,3);c instanceof A&&c.byteLength===2",
            "let b=new ArrayBuffer(4,{maxByteLength:4});new Uint8Array(b).fill(5);b.constructor={[Symbol.species]:function(n){b.resize(2);let c=new ArrayBuffer(n+1);new Uint8Array(c).fill(9);return c}};let a=new Uint8Array(b.slice(1));a.length===4&&a[0]===5&&a[1]===9&&a[3]===9",
            "let b=new ArrayBuffer(4);b.constructor={[Symbol.species]:function(n){b.transfer();return new ArrayBuffer(n)}};try{b.slice(0)}catch(e){e instanceof TypeError&&b.detached}",
            "let b=new ArrayBuffer(4,{maxByteLength:4});let c=b.slice({valueOf(){b.resize(0);return 2}});c.byteLength===2&&new Uint8Array(c)[0]===0",
            "let b=new SharedArrayBuffer(4);b.constructor={[Symbol.species]:ArrayBuffer};try{b.slice(0)}catch(e){e instanceof TypeError}",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn immutable_storage_and_typed_array_results() {
    for stress in [false, true] {
        for source in [
            "let a=new Uint8Array([8,7,6]);let b=a.buffer.transferToImmutable(4);a.byteLength===0&&b.immutable&&!b.resizable&&new Uint8Array(b)[3]===0",
            "let b=new ArrayBuffer(8,{maxByteLength:10});new Uint8Array(b).fill(5);let x=b.transferToImmutable({valueOf(){b.resize(1);return 2}});b.detached&&new Uint8Array(x)[1]===0",
            "let a=new Uint8Array([2,3]);a.buffer.constructor=null;let b=a.buffer.sliceToImmutable();a[0]=7;let v=new Uint8Array(b);v[0]=1;b.immutable&&v[0]===2&&v.subarray(1).buffer===b&&!v.slice().buffer.immutable",
            "let b=new ArrayBuffer(4).transferToImmutable();let a=new Int32Array(b);Atomics.load(a,0)===0&&!Reflect.set(a,'0',1)&&Reflect.defineProperty(a,'0',{value:0})&&!Reflect.defineProperty(a,'0',{value:-0})",
            "let a=Int16Array.from([3,11,-4],x=>x*2);a.sort().reverse().copyWithin(1,0,2);a[0]===22&&a[1]===22&&a[2]===6",
            "let a=Float64Array.of(NaN,0,-0,2).sort();Object.is(a[0],-0)&&Object.is(a[1],0)&&a[2]===2&&Number.isNaN(a[3])",
            "class A extends Int8Array{static get [Symbol.species](){return Int16Array}}let a=A.of(4,3,1);let r=a.map(x=>100*x).filter(x=>x>200);r instanceof Int16Array&&r[0]===400&&r[1]===300&&a.slice(1) instanceof Int16Array",
            "let a=Uint8Array.fromHex('00ff30');let r=a.setFromBase64('Zm9v');r.read===4&&r.written===3&&a.toHex()==='666f6f'&&a.toBase64()==='Zm9v'",
            "let a=Uint8Array.fromBase64('_w',{alphabet:'base64url'});a.setFromHex('aa');a.toBase64({omitPadding:true})==='qg'",
            "let v=new Uint8Array(new ArrayBuffer(4).transferToImmutable());let n=0;try{v.setFromBase64('AA==',{get alphabet(){n++}})}catch(e){e instanceof TypeError&&n===0&&v.toHex()==='00000000'}",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn primitive_arrays_trace_new_references_after_collection() {
    let mut realm = runtime(true).into_realm();
    for script in [
        "let a=new Array(1000);a.fill(0);a[50]={x:42};a[50].x===42",
        "a[50]=0;Object.defineProperty(a,51,{get(){return 12}});a[51]===12",
        "let b=[0,1];b[1]=Symbol('key');b[1].description==='key'",
        "let c=[0];Object.setPrototypeOf(c,{x:1});c.x===1",
        "let d={x:0};Object.defineProperty(d,'x',{get(){return 3}});d.x===3",
    ] {
        assert_eq!(
            realm
                .evaluate_script(script)
                .unwrap_or_else(|e| panic!("{script}: {e:?}")),
            Boolean(true)
        );
    }
}

#[test]
fn typed_array_copies_callbacks_and_search() {
    for stress in [false, true] {
        for source in [
            "let a=Uint8Array.of(1,2,3,4);a.constructor={[Symbol.species]:function(){return a.subarrayCopy}};a.subarrayCopy=new Uint8Array(a.buffer,1);a.slice(0,3).join()==='1,1,1'",
            "let b=new ArrayBuffer(4,{maxByteLength:6});let a=new Uint8Array(b);a.set([1,2,3,4]);a.copyWithin(2,{valueOf(){b.resize(6);return 0}});a.join()==='1,2,1,2,0,0'",
            "let a=Int8Array.of(3,2,1);a.with(-2,7).join(':')==='3:7:1'&&a.toReversed().toString()==='1,2,3'&&a.toSorted()[0]===1&&a[0]===3",
            "let a=BigInt64Array.of(3n,-5n);a.toSorted()[0]===-5n&&a.with(0,'7')[0]===7n&&a.reduceRight((a,b)=>a-b)===-8n",
            "let a=Int8Array.of(2,3,2);Object.defineProperty(a,'length',{value:1});a.findLastIndex(x=>x===2)===2&&a.indexOf(3)===1&&a.lastIndexOf(2,-2)===0&&a.includes(2,2)&&a.every(x=>x>0)",
            "let b=new ArrayBuffer(4);let a=new Uint8Array(b);let seen=[];a.forEach((x,i)=>{if(!i)b.transfer();seen.push(x)});seen.length===4&&seen[0]===0&&seen[3]===undefined",
            "let a=Uint8Array.of(0,0);a.set({length:2,0:7,get 1(){return a[0]+1}});a.join()==='7,8'",
            "let a=Uint8Array.of(1,2,3);let source=a.subarray(0,2);Object.defineProperty(source,'length',{value:0});a.set(source,1);a.join()==='1,1,2'",
            "let b=new ArrayBuffer(8);let bytes=new Uint8Array(b);bytes.set([1,0,192,127]);new Float32Array(b).set(new Float32Array(b,0,1),1);bytes[4]===1&&bytes[7]===127",
            "['',''].toLocaleString()===','&&Int8Array.of(1,2).toLocaleString()==='1,2'",
            "let a=Uint8Array.of(2,3);Number.prototype.toLocaleString=function(){return 'N'+this};a.toLocaleString()==='N2,N3'",
            "let a=Float64Array.of(NaN,-0);a.includes(NaN)&&a.indexOf(NaN)===-1&&a.lastIndexOf(0)===1",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn private_names_and_receiver_identity() {
    for stress in [false, true] {
        for source in [
            "class A{accessor x=2;accessor #y=3;get sum(){return this.x+this.#y}}let a=new A();a.x=4;a.sum===7&&!Object.hasOwn(a,'x')&&Reflect.ownKeys(a).length===0",
            "class A{static accessor x=3}class B extends A{}try{B.x}catch(e){e instanceof TypeError&&A.x===3}",
            "class A{accessor x}let d=Object.getOwnPropertyDescriptor(A.prototype,'x');d.get.name==='get x'&&d.set.name==='set x'&&d.set.length===1&&!d.enumerable&&d.configurable",
            "let k=Symbol('x');class A{accessor [k]=5}let a=new A();a[k]===5&&a.__lookupGetter__(k).name==='get [x]'",
            "class A{#m(){return 2}f(){return this.#m()}}let a=new A();a.__defineGetter__('#m',()=>0);a['#m']===0&&a.f()===2&&a.__lookupSetter__('#m')===undefined",
            "let x=0,o={};o.__defineGetter__('a',()=>x);o.__defineSetter__('a',v=>x=v);let p=Object.create(o);p.a=4;p.a===4&&p.__lookupGetter__('a')===o.__lookupGetter__('a')",
            "class A { static #x=1; static {this.#x++} static get x(){return this.#x} } A.x===2",
            "class A{#x=1;get(){return this.#x}}let a=new A();try{a.get.call(new Proxy(a,{get(){throw 7}}))}catch(e){e instanceof TypeError}",
            "class A{#x=2;get x(){return this.#x}set x(v){this.#x=v}}let a=new A();a.x=5;Object.freeze(a);a.x=7;a.x===7&&Reflect.ownKeys(a).length===0",
            "class A{#n=1;#m(x){return this.#n+x}read(){return this.#m(2)}}new A().read()===3",
            "class A{#y={n:4};get #x(){return this.#y.n}set #x(v){this.#y.n=v}f(){this.#x+=3;return this.#x}}new A().f()===7",
            "class A{static #x=1;static has(o){return #x in o}static read(){return this.#x}}class B extends A{}let ok=false;try{B.read()}catch(e){ok=e instanceof TypeError}ok&&A.has(A)&&!B.has(B)&&!A.has(new A())",
            "class A{#x=this.#m();#m(){return 2}static read(o){return o?.#x}}A.read(null)===undefined&&A.read(new A())===2",
            "class A{#m(){}static has(o){return #m in o}}let i=new A();A.has(i)&&!A.has(Object.create(i))&&!A.has(new Proxy(i,{has(){throw 1}}))",
            "let make=()=>class{#x=1;has(o){return #x in o}};let A=make(),B=make(),a=new A();a.has(a)&&!a.has(new B())",
            "class A{#x=4;f(){return this.#x}}class B extends A{#x=6;g(){return this.#x}}let b=new B();b.f()===4&&b.g()===6",
            "class A{#v;read(){return this.#v}set(o){[this.#v]=o}}let a=new A();a.set([7]);a.read()===7",
            "class A{#m(){}test(){this.#m=4}}try{new A().test()}catch(e){e instanceof TypeError}",
            "class A{#x;static f(o){o.#x=(n=1)}}let n=0;try{A.f({})}catch(e){e instanceof TypeError&&n===1}",
            "class Base{constructor(o){return o}}class A extends Base{#x=1;static read(o){return o.#x}}let o={};new A(o);try{new A(o)}catch(e){e instanceof TypeError&&A.read(o)===1}",
            "class A{#x=1;static [Symbol.iterator](){return [1].values()}#f=()=>this.#x;get(){return [this.#f.name,this.#f()]}}new A().get().join()==='#f,1'",
            "class A{#x;static check(v){return #x in v}}try{A.check(1)}catch(e){e instanceof TypeError}",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(source)
                    .unwrap_or_else(|e| panic!("{source} {e:?}")),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn generator_resume_and_delegation() {
    for stress in [false, true] {
        for script in [
            "function* g(){let [x=yield 1]=[];return x}let i=g();i.next().value===1&&i.next(4).value===4",
            "function* g(){try{throw {}}catch({a=yield 1}){return a}}let i=g();i.next().value===1&&i.next(5).value===5",
            "function* g(){for(let [x=yield 3] of [[]])return x}let i=g();i.next().value===3&&i.next(7).value===7",
            "function* g(){let a={};({[yield 1]:a[yield 2]=yield 3}={});return a.x}let i=g();i.next().value===1&&i.next('p').value===2&&i.next('x').value===3&&i.next(4).value===4",
            "let log='';function* h(x,v){try{yield v}finally{log+=x}}function* g(){let [[a=yield 1]]=h('a',h('b'))}let i=g();i.next();i.return(7).value===7&&log==='ba'",
            "function* h(){try{yield undefined}finally{throw 8}}function* g(){let [a=yield 1]=h()}let i=g();i.next();try{i.return(2)}catch(e){e===8}",
            "function* h(){try{yield undefined}finally{throw 8}}function* g(){let [a=yield 1]=h()}let i=g();i.next();try{i.throw(2)}catch(e){e===2}",
            "function* g(){let x=yield 1;yield x+1;return 5}let i=g();i.next(3).value===1&&i.next(4).value===5&&i.next().value===5&&i.next().done",
            "let n=0;function* g(a=++n){++n;yield a}let i=g();n===1&&i.next().value===1&&n===2",
            "function* g(){try{yield 1}catch(e){yield e}finally{yield 3}}let i=g();i.next();i.throw(2).value===2&&i.return(8).value===3&&i.next().value===8",
            "function* g(){yield* [1,2];return 3}function* h(){yield yield* g()}[...h()].join()==='1,2,3'",
            "function* g(){let n=0;try{i.next()}catch(e){if(e instanceof TypeError)n++}yield n}let i=g();i.next().value===1",
            "let o={*g(){yield this}};let i=o.g();i.next().value===o&&i.next().done",
            "let G=Object.getPrototypeOf(function*(){}).constructor;let f=new G('n','yield n');f(5).next().value===5",
            "function* g(){yield 2}let i=g();i.return(5).value===5&&i.next().done",
            "let n=0;function* g(){try{yield 1;yield 2}finally{n++}}for(let v of g()){break}n===1",
            "function* g(){return yield* [1,2]}let i=g();i.next();try{i.throw(1)}catch(e){e instanceof TypeError&&i.next().done}",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(script)
                    .unwrap_or_else(|e| panic!("{script}: {e:?}")),
                Boolean(true),
                "{script}"
            );
        }
        let mut realm = runtime(stress).into_realm();
        realm.evaluate_script("function* g(){let a={x:5};try{yield 1;return a}finally{yield 2}}let i=g();i.next()").unwrap();
        assert_eq!(
            realm.evaluate_script("i.next().value===2").unwrap(),
            Boolean(true)
        );
        assert_eq!(
            realm.evaluate_script("i.next().value.x").unwrap(),
            Number(5.)
        );
    }
}

#[test]
fn exact_sum_rounds_after_cancellation() {
    for stress in [false, true] {
        for script in [
            "let m=Number.MAX_VALUE;Math.sumPrecise([m,m,-m,-m,Number.MIN_VALUE])===Number.MIN_VALUE",
            "Math.sumPrecise([1,2**-53])===1&&Math.sumPrecise([1,2**-53,Number.MIN_VALUE])===1+Number.EPSILON",
            "Object.is(Math.sumPrecise([]),-0)&&Object.is(Math.sumPrecise([-0,-0]),-0)&&Object.is(Math.sumPrecise([1,-1]),0)",
            "let done=false;function* g(){try{yield NaN;yield '1'}finally{done=true}}try{Math.sumPrecise(g())}catch(e){e instanceof TypeError&&done}",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm.evaluate_script(script).unwrap(),
                Boolean(true),
                "{script}"
            );
        }
    }
}

#[test]
fn numeric_prefix_parsers() {
    for stress in [false, true] {
        for script in [
            "Number.parseInt===parseInt&&Number.parseFloat===parseFloat&&!Object.hasOwn(BigInt,'parseInt')",
            r"Object.is(parseInt('-0x0'),-0)&&parseInt('\ufeff+0xF!')===15&&parseInt('0x10',10)===0",
            "let s='';let n=parseInt({toString(){s+='a';return '10'}},{valueOf(){s+='b';return 4294967298}});n===2&&s==='ab'",
            r"parseFloat('.5e+')===0.5&&parseFloat('1e-1\ud800')===0.1&&parseFloat('-Infinity!')===-Infinity&&isNaN(parseFloat('inf'))",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm.evaluate_script(script).unwrap(),
                Boolean(true),
                "{script}"
            );
        }
    }
}

#[test]
fn uri_utf8_and_reserved_characters() {
    for stress in [false, true] {
        for script in [
            "encodeURI('a b/#?😀')==='a%20b/#?%F0%9F%98%80'&&encodeURIComponent('/#?')==='%2F%23%3F'",
            "decodeURI('%2f%23%3f%41')==='%2f%23%3fA'&&decodeURIComponent('%2f%23%3f%F0%9F%98%80')==='/#?😀'",
            r"decodeURI('\ud800')==='\ud800'",
            r"try{encodeURI('\udfff')}catch(e){e instanceof URIError}",
            "['%','%1','%x0','%80','%c0%af','%E0%80%80','%ED%A0%80','%F4%90%80%80','%F0%90%80'].every(s=>{try{decodeURI(s)}catch(e){return e instanceof URIError}})",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm.evaluate_script(script).unwrap(),
                Boolean(true),
                "{script}"
            );
        }
    }
}

#[test]
fn immutable_root_and_function_metadata() {
    for stress in [false, true] {
        for script in [
            "let p=Object.prototype;Reflect.setPrototypeOf(p,null)&&!Reflect.setPrototypeOf(p,{})&&p.__proto__===null",
            "let o={},p={value:2};o.__proto__=p;o.__proto__=1;o.value===2&&o.__proto__===p",
            "let f=Object.getOwnPropertyDescriptor(Function.prototype,'caller').get;Object.isFrozen(f)&&Object.getOwnPropertyNames(f).join()==='length,name'",
            "Object.getOwnPropertyNames(Math.abs).slice(0,2).join()==='length,name'&&Function.prototype.name===''&&Function.prototype.length===0",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm.evaluate_script(script).unwrap(),
                Boolean(true),
                "{script}"
            );
        }
    }
}

#[test]
fn function_source_spans_and_initial_names() {
    for stress in [false, true] {
        for script in [
            "delete decodeURI.length;decodeURI.length===0&&!Object.hasOwn(decodeURI,'length')",
            r"function \u0061(x) { /* c */ return x } a.toString()==='function \\u0061(x) { /* c */ return x }'",
            "let f=(x /*🦀*/) => x;f.toString()==='(x /*🦀*/) => x'",
            "let obj={get /* x */ a(){return 4}};Object.getOwnPropertyDescriptor(obj,'a').get.toString()==='get /* x */ a(){return 4}'",
            "class A { constructor(x){} } A.toString()==='class A { constructor(x){} }'",
            "class A {static /* comment */ ['a'] () {}} A.a.toString()===\"['a'] () {}\"",
            "let f=Math.abs;Object.defineProperty(f,'name',{get(){throw 2}});f.toString()==='function abs() { [native code] }'",
            "let p=new Proxy(function(){},{get(){throw 1}});Function.prototype.toString.call(p)==='function () { [native code] }'",
            r"let f=new Function('return 2');f.toString()==='function anonymous(\n) {\nreturn 2\n}'",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(script)
                    .unwrap_or_else(|e| panic!("{script}: {e:?}")),
                Boolean(true),
                "{script}"
            );
        }
    }
}

#[test]
fn eval_realm_strictness_and_bindings() {
    for stress in [false, true] {
        for script in [
            "let x=1;function f(){let x=2;return [eval('x'),(eval)('x'),(0,eval)('x'),eval?.('x')].join()}f()==='2,2,1,1'",
            "function f(){return (()=>eval('new.target'))()}new f()===f&&f()===undefined",
            "let o={m(){return (()=>eval('super.x'))()}};Object.setPrototypeOf(o,{x:5});o.m()===5",
            "let o={m(){function f(){return eval('super.x')}return f()}};try{o.m()}catch(e){e instanceof SyntaxError}",
            "class A{constructor(x){this.x=x}}class B extends A{constructor(){eval('super(7)')}}new B().x===7",
            "function f(){let x=0;try{eval('new.target;x=1;if(true)return')}catch(e){return e instanceof SyntaxError&&x===0}}f()",
            "function f(){try{eval('new.target;}function g(){')}catch(e){return e instanceof SyntaxError}}f()",
            "function f(){return eval('new.target;function g(){return 4}g()')}f()===4",
            "class A{#x=4; y=eval('this.#x');m(){return function(o){return eval('o.#x')}}}let a=new A();a.y===4&&a.m()(a)===4",
            "class A{#x=4;m(){return class B{#x=7;get(){return eval('this.#x')}}}}let B=new A().m();new B().get()===7",
            "let changed=false;class A{x=eval('changed=true;()=>arguments')}try{new A()}catch(e){!changed&&e instanceof SyntaxError}",
            "class A{static x=eval('new.target');y=eval('function f(){return arguments[0]}f(9)')}A.x===undefined&&new A().y===9",
            "let a={};eval(a)===a&&eval()===undefined",
            "function f(x){return eval('arguments[0]+x')}f(7)===14",
            "function f(){'use strict';return eval('var x;')===undefined&&typeof x==='undefined'}f()",
            "function f(){eval('var a=5;');return a===5&&delete a&&typeof a==='undefined'}f()",
            "function f(){let x=2;try{eval('var y=1;var x')}catch(e){return e instanceof SyntaxError&&typeof y==='undefined'}}f()",
            "let f=eval('let y=4;()=>y');f()===4&&typeof y==='undefined'",
            "let x=3;function f(){let x=2;let z={eval};return z.eval('x')}f()===3",
            "let x=3;function f(){let x=2;return eval.call(null,'x')}f()===3",
            "eval('var y=4');Object.getOwnPropertyDescriptor(this,'y').configurable&&delete y",
            "let x=0;try{eval('x=1;return 3')}catch(e){x===0&&e instanceof SyntaxError}",
            "let x=0;try{eval('x=1;super.x')}catch(e){x===0&&e instanceof SyntaxError}",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(script)
                    .unwrap_or_else(|e| panic!("{script}: {e:?}")),
                Boolean(true),
                "{script}"
            );
        }
    }
}

#[test]
fn eval_errors_do_not_match_strings_or_outer_parse_errors() {
    let runtime = runtime(true);
    let monitor = runtime.monitor();
    let mut realm = runtime.into_realm();
    for (input, expected) in [
        ("eval('let = ;')", Some("SyntaxError")),
        ("throw 'SyntaxError: Invalid eval source'", None),
        ("let = ;", None),
    ] {
        assert!(realm.evaluate_script(input).is_err());
        assert_eq!(monitor.stats().uncaught_native, expected);
    }
}

#[test]
fn temporal_instants_and_calendar_fields() {
    for stress in [false, true] {
        for script in [
            "let v=new Date(-1).toTemporalInstant();v.epochNanoseconds===-1000000n&&v.toString()==='1969-12-31T23:59:59.999Z'",
            "let d=Temporal.PlainDate.from('2024-01-31');let e=d.add({months:1});e.toString()==='2024-02-29'&&d.until(e).days===29&&d.day===31",
            "let d=Temporal.PlainDate.from({year:2024,monthCode:'M03',day:10});let z=d.toZonedDateTime({timeZone:'America/New_York',plainTime:'02:30'});z.hour===3&&z.minute===30&&z.offset==='-04:00'",
            "let d=new Temporal.PlainDate(2024,2,29);d.with({year:2023}).equals('2023-02-28')&&d.toPlainMonthDay().day===29&&d.toPlainYearMonth().daysInMonth===29",
            "let d=new Temporal.PlainDate(2024,2,29);d.toLocaleString('en-US',{timeZone:'Pacific/Kiritimati'})==='2/29/2024'",
            "let d=Temporal.PlainMonthDay.from({year:1000000000000004,month:2,day:29});d.day===29&&d.toPlainDate({year:2023}).day===28",
            "let m=Temporal.PlainYearMonth.from('2024-01');let n=m.add({months:2});n.toString()==='2024-03'&&n.since(m).months===2&&m.toPlainDate({day:31}).day===31",
            "let d=Temporal.PlainDateTime.from('2024-02-29T23:45');d.add({minutes:15}).toString()==='2024-03-01T00:00:00'&&d.with({hour:2}).hour===2",
            "let d=new Temporal.PlainDate(1919,3,31);let timeZone='America/Toronto';let a=d.toZonedDateTime(timeZone);let b=d.toZonedDateTime({timeZone,plainTime:'00:00'});a.until(b).minutes===30&&a.minute===30",
            "let z=Temporal.ZonedDateTime.from('2024-03-10T00:00[America/New_York]');z.hoursInDay===23&&z.add({days:1}).since(z).hours===23&&z.getTimeZoneTransition('next').hour===3",
            "let z=Temporal.ZonedDateTime.from('2024-03-10T06:30Z[UTC]');z.withTimeZone('America/New_York').hour===1&&z.getTimeZoneTransition('next')===null",
            "let d=new Temporal.PlainDateTime(2024,2,29,13);d.monthCode==='M02'&&d.daysInMonth===29&&d.inLeapYear&&d.hour===13",
            "let n=Temporal.Now;n.timeZoneId()==='UTC'&&n.instant().epochNanoseconds%1000000n===0n&&n.plainTimeISO() instanceof Temporal.PlainTime&&n.zonedDateTimeISO('Asia/Tokyo').timeZoneId==='Asia/Tokyo'",
            "let t=Temporal.PlainTime.from('23:59:59.999999999');t.add({nanoseconds:1}).toString()==='00:00:00'&&t.round('minute').hour===0",
            "let t=Temporal.PlainTime.from('1200');t.with({minute:30}).since(t).minutes===30&&Temporal.PlainTime.compare(t,'13:00')===-1",
            "let t=new Temporal.PlainTime(9);let rejected=false;try{t.with({minute:-1},{overflow:'reject'})}catch(e){rejected=e instanceof RangeError}rejected&&t.with({minute:-1}).minute===0",
            "let t=new Temporal.PlainTime(23,59,58,999,998,997);t.minute===59&&t.nanosecond===997",
            "let i=new Temporal.Instant(0n);let d=i.until(i.add({seconds:1,milliseconds:500}));d.toString()==='PT1.5S'&&d.total('milliseconds')===1500",
            "let d=Temporal.Duration.from({minutes:3});let f=new Intl.DurationFormat('en');let s=d.toLocaleString('en');Object.defineProperty(d,'minutes',{get(){throw 1}});s===f.format(d)&&s===f.format({minutes:3})",
            "let d=Temporal.Duration.from('PT1H30M');d.round('hour').hours===2&&d.with({minutes:0}).minutes===0&&d.minutes===30",
            "let d=Temporal.Duration.from('P1D');let relativeTo={year:2024,month:3,day:10,timeZone:'America/New_York'};d.total({unit:'hours',relativeTo})===23&&d.total('hours')===24",
            "let d=Temporal.Duration.from('P1M');d.total({unit:'days',relativeTo:Temporal.PlainDate.from('2024-02-01')})===29",
            "let d=Temporal.Duration.from('PT1S');let ok=false;try{d.round({})}catch(e){ok=e instanceof RangeError}ok&&d.round({largestUnit:'auto'}).seconds===1",
            "let d=new Temporal.Duration(0,0,0,0,0,-1);d.sign===-1&&!d.blank&&d.minutes===-1",
            "let i=Temporal.Instant.from('2024-03-10T07:00Z');let d=i.toZonedDateTimeISO('America/New_York');d.hour===3&&d.offset==='-04:00'&&d.toInstant().equals(i)",
            "let i=Temporal.Instant.fromEpochNanoseconds(-1n);i.epochMilliseconds===-1&&i.round('second').epochNanoseconds===0n",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(script)
                    .unwrap_or_else(|e| panic!("{script}: {e:?}")),
                Boolean(true),
                "{script}"
            );
        }
    }
}

#[test]
fn temporal_range_shares_the_local_date() {
    let mut realm = runtime(false).into_realm();
    let script = r#"
        let format = new Intl.DateTimeFormat("en-US", {timeZone: "Pacific/Apia"});
        let a = new Temporal.PlainDateTime(2021, 8, 4, 0, 30, 45);
        let b = a.with({hour:23});
        let parts = format.formatRangeToParts(a,b);
        parts.filter(p => p.type === "day").length === 1 &&
        parts.find(p => p.type === "day").source === "shared" &&
        parts.map(p => p.value).join("") === format.formatRange(a,b) &&
        format.formatRange(a,b).startsWith("8/4/2021, 12:30:45")
    "#;
    assert_eq!(realm.evaluate_script(script).unwrap(), Boolean(true));
}

#[test]
fn plain_datetime_keeps_the_wall_clock_in_a_distant_zone() {
    let mut realm = runtime(false).into_realm();
    let script = r#"
        let options = {timeZone:"Pacific/Apia", hourCycle:"h23", year:"numeric", month:"numeric", day:"numeric", hour:"numeric", minute:"numeric", second:"numeric"};
        let t = Temporal.PlainDateTime.from("2021-08-04T00:30:45.123456789");
        t.toLocaleString("en", options) + "|" + t.with({hour:23}).toLocaleString("en", options)
    "#;
    assert_eq!(
        realm.evaluate_script(script).unwrap(),
        ScriptValue::String("8/4/2021, 00:30:45|8/4/2021, 23:30:45".into())
    );
}

#[test]
fn function_instance_hooks_and_caller_boundaries() {
    for stress in [false, true] {
        for script in [
            "let mark={ [Symbol.hasInstance](v){return this===mark && v===42} }; 42 instanceof mark && !(1 instanceof mark)",
            "function F(){} let B=F.bind(null); Object.defineProperty(F,Symbol.hasInstance,{value:x=>x===1}); 1 instanceof B",
            "function a(){return b()} function b(){return b.caller} a()===a && b.caller===null",
            "function a(){'use strict';return b()} function b(){return b.caller} a()===null",
            "function a(){'use strict';return b()} function b(){return b.caller} Object.defineProperty(a,'caller',Object.getOwnPropertyDescriptor(b,'caller')); a()===null",
            "function a(){return eval('b()')} function b(){return b.caller} a()===null",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm
                    .evaluate_script(script)
                    .unwrap_or_else(|e| panic!("{script}: {e:?}")),
                Boolean(true),
                "{script}"
            );
        }
    }
}

#[test]
fn temporal_transitions_require_a_change_of_offset() {
    let mut realm = runtime(false).into_realm();
    let script = r#"
        let t = Temporal.Instant.from("1966-07-01T00:00Z");
        let city = t.toZonedDateTimeISO("America/New_York");
        let federal = t.toZonedDateTimeISO("EST5EDT");
        let paris = new Temporal.PlainDateTime(1800,1,1).toZonedDateTime("Europe/Paris");
        let transition = paris.getTimeZoneTransition("next");
        !city.equals(federal) && city.offset !== federal.offset &&
        transition.toInstant().toString() === "1911-03-10T23:50:39Z" &&
        transition.subtract({nanoseconds:1}).getTimeZoneTransition("next").equals(transition) &&
        transition.getTimeZoneTransition("previous") === null
    "#;
    assert_eq!(realm.evaluate_script(script).unwrap(), Boolean(true));
}

#[test]
fn temporal_fixed_zones_use_localized_gmt_offsets() {
    let mut realm = runtime(false).into_realm();
    for (zone, suffix) in [
        ("+00:00", "GMT"),
        ("+01:00", "GMT+1"),
        ("-01:00", "GMT-1"),
        ("+05:30", "GMT+5:30"),
    ] {
        let script = format!("new Temporal.ZonedDateTime(0n, '{zone}').toLocaleString('en')");
        let ScriptValue::String(text) = realm.evaluate_script(&script).unwrap() else {
            panic!()
        };
        assert!(text.ends_with(suffix), "{zone}: {text}");
    }
}

#[test]
fn tagged_template_sites_survive_collection_and_preserve_raw_strings() {
    for stress in [false, true] {
        let mut realm = runtime(stress).into_realm();
        let setup = r#"
            let saved;
            let tag = { call(parts, item) {
                if (!saved) saved = parts;
                return this === tag && saved === parts && Object.isFrozen(parts)
                    && Object.isFrozen(parts.raw) && parts[0] === "\n"
                    && parts.raw[0] === "\\n" && parts[1] === undefined
                    && parts.raw[1] === "\\x" && item === tag;
            }};
            function run() { return tag.call`\n${tag}\x`; }
            run()
        "#;
        assert_eq!(realm.evaluate_script(setup).unwrap(), Boolean(true));
        assert_eq!(realm.evaluate_script("run()").unwrap(), Boolean(true));
        assert_eq!(
            realm.evaluate_script(r#"tag.call`\n${tag}\x`"#).unwrap(),
            Boolean(false)
        );
    }
}

#[test]
fn unicode_regexp_letter_escapes() {
    for source in [r"/\A/u", r"/\Z/v", r"/\z/u"] {
        assert!(matches!(
            compile(&Source::from_utf8(source.as_bytes()).unwrap(), Goal::Script),
            Err(Error::Syntax { .. })
        ));
    }
    let mut realm = runtime(false).into_realm();
    let script = r#"
        let atoms="", classes="";
        for (let c of "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz") {
            try { new RegExp("\\"+c, "u"); atoms+=c } catch(e) { if (!(e instanceof SyntaxError)) throw e }
            try { new RegExp("[\\"+c+"]", "u"); classes+=c } catch(e) { if (!(e instanceof SyntaxError)) throw e }
        }
        atoms+"|"+classes
    "#;
    assert_eq!(
        realm.evaluate_script(script).unwrap(),
        ScriptValue::String("BDSWbdfnrstvw|DSWbdfnrstvw".into())
    );
}

#[test]
fn regexp_anchored_repeat_and_outer_group_captures() {
    for text in [
        r"/^\p{ASCII}+$/u.test('x'.repeat(70000))",
        r"/^a+?$/m.exec('aaa\naa')[0]==='aaa'",
        r"/^(?:a|ab)+?$/.test('aba')",
        r"let r=new RegExp('('.repeat(200)+'a|b'+')'.repeat(200),'d'); let a=r.exec('cb'); a.length===201 && a[200]==='b' && a.indices[200].join()==='1,2'",
        r"new RegExp('(?:'.repeat(200)+'a'+')'.repeat(200)).exec('a').length===1",
        r"/\\A/u.test('\\A') && /\A/.test('A')",
    ] {
        let mut realm = runtime(false).into_realm();
        assert_eq!(
            realm
                .evaluate_script(text)
                .unwrap_or_else(|e| panic!("{text}: {e:?}")),
            Boolean(true),
            "{text}"
        );
    }
}

#[test]
fn array_species_and_sparse_observation_order() {
    for stress in [false, true] {
        for (source, expected) in [
            (
                "let log=[];class A extends Array {static get [Symbol.species]() {return class {constructor(n){log.push(n)} set 0(v){throw 1}}}} let r=new A(3,4).map(x=>{log.push(x);return x+1});[...log,r[0],r[1]].join()",
                "2,3,4,4,5",
            ),
            (
                "let a=[1];a.length=1000000;let p=Object.create(Array.prototype);Object.setPrototypeOf(a,p);let r=a.map((x,i)=>{if(!i)p[999999]=42;return x});[r.length,r[999999]].join()",
                "1000000,42",
            ),
            (
                "let a=new Proxy(Array(2),{deleteProperty(){throw 1}});a.reverse();String(a.length)",
                "2",
            ),
            (
                "let log=[];let a={get [Symbol.iterator](){log.push('get');return function(){log.push('call');return [1].values()}}};Array.from.call(function(){log.push('new')},a);log.join()",
                "get,new,call",
            ),
            (
                "let a=[[1],2];Object.defineProperty(a[0],0,{get(){a[1]=3;return 1}});a.flat().join()",
                "1,3",
            ),
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm.evaluate_script(source).unwrap(),
                ScriptValue::String(expected.into()),
                "{source}"
            );
        }
    }
}

#[test]
fn data_view_metadata_tracks_bounds() {
    for stress in [false, true] {
        let mut realm = runtime(stress).into_realm();
        let source = r#"
            let b = new ArrayBuffer(4, {maxByteLength:8});
            let v = new DataView(b,1,2);
            let log = [Object.prototype.toString.call(v)];
            function inspect() {
                log.push(v.byteOffset,v.byteLength);
                try {log.push(v.getUint8(0))} catch(e) {log.push(e.name)}
            }
            b.resize(2); inspect();
            b.resize(4); inspect();
            b.transfer(); inspect();
            log.join();
        "#;
        assert_eq!(
            realm.evaluate_script(source).unwrap(),
            ScriptValue::String("[object DataView],0,0,TypeError,1,2,0,0,0,TypeError".into())
        );
    }
}

#[test]
fn buffer_constructor_order_and_allocation_bounds() {
    for stress in [false, true] {
        for source in [
            "for (const C of [ArrayBuffer,SharedArrayBuffer]) {let nt=new Proxy(function(){},{get(){throw 1}});let e;try{Reflect.construct(C,[2,{maxByteLength:1}],nt)}catch(x){e=x}if(!(e instanceof RangeError))throw 2} true",
            "for (const C of [ArrayBuffer,SharedArrayBuffer]) {let e;try{new C(0,{maxByteLength:2**47})}catch(x){e=x}if(!(e instanceof RangeError))throw 1} true",
            "let b=new ArrayBuffer(1,{maxByteLength:2});b.transfer();let called=false;try {b.resize({valueOf(){called=true;return 1}})}catch(e){called&&e instanceof TypeError}",
            "let src={length:{valueOf(){return 2}},0:{valueOf(){src[1]=7;return 1}},1:0};new Uint8Array(src).join()==='1,7'",
            "let e;try{new Float64Array({length:2**53,get 0(){throw 1}})}catch(x){e=x}e instanceof RangeError",
        ] {
            let mut realm = runtime(stress).into_realm();
            assert_eq!(
                realm.evaluate_script(source).unwrap(),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn async_generator_identity_and_suspension() {
    for stress in [false, true] {
        let mut realm = runtime(stress).into_realm();
        for source in [
            "let count=0; async function* g(a=++count){count+=2;yield a} let iter=g(); count===1",
            "iter[Symbol.asyncIterator]()===iter && Object.getPrototypeOf(iter)===g.prototype",
            "let sync=(function*(){})();let rejected=false;try{sync.next.call(iter)}catch(e){rejected=e instanceof TypeError}rejected && count===1",
            "let C=g.constructor;let h=new C('x','yield x');Object.getPrototypeOf(h)===C.prototype && Object.getPrototypeOf(h.prototype)===C.prototype.prototype",
            "let other=h.call(null,1);Object.prototype.toString.call(other)==='[object AsyncGenerator]'",
        ] {
            assert_eq!(
                realm.evaluate_script(source).unwrap(),
                Boolean(true),
                "{source}"
            );
        }
    }
}

#[test]
fn cross_realm_globals_callbacks_and_errors_survive_collection() {
    for stress in [false, true] {
        let mut rt = runtime(stress);
        rt.install_test262_realms().unwrap();
        let mut r = rt.into_realm();
        r.evaluate_script(
            r#"
            let x = 1, child = $262.createRealm(), g = child.global;
            let run = child.evalScript("let x = 40; cb => cb(++x)");
        "#,
        )
        .unwrap();
        assert_eq!(
            r.evaluate_script(
                r#"
            run(y => y + x) === 42 && child.evalScript("x") === 41 &&
            g.x === undefined && g.Object !== Object &&
            g.Symbol.iterator === Symbol.iterator && g.Symbol.for("x") === Symbol.for("x") &&
            g.Symbol("x") !== Symbol("x") &&
            Object.getPrototypeOf(Array.prototype.map.call(new g.Array(), x=>x)) === Array.prototype
        "#
            )
            .unwrap(),
            Boolean(true)
        );
        assert_eq!(
            r.evaluate_script(
                r#"
            try { child.evalScript("null.x") }
            catch (e) { e instanceof g.TypeError && !(e instanceof TypeError) && x === 1 }
        "#
            )
            .unwrap(),
            Boolean(true)
        );
        assert_eq!(
            r.evaluate_script(
                r#"
            let F = g.eval("(async function*(){})").constructor;
            function Target() {}
            Target.prototype = null;
            let fn = Reflect.construct(F, [], Target);
            Object.getPrototypeOf(fn) === (async function*(){}).constructor.prototype &&
            Object.getPrototypeOf(fn.prototype) === F.prototype.prototype &&
            fn() instanceof g.Object
        "#
            )
            .unwrap(),
            Boolean(true)
        );
    }
}

#[test]
fn cross_realm_host_is_opt_in_and_charges_the_agent() {
    assert_eq!(
        runtime(false)
            .into_realm()
            .evaluate_script("typeof $262 === 'undefined'")
            .unwrap(),
        Boolean(true)
    );
    let mut rt = Runtime::new(Limits {
        live_cells: 64,
        ..Limits::default()
    })
    .unwrap();
    rt.install_test262_realms().unwrap();
    let mut r = rt.into_realm();
    assert_eq!(
        r.evaluate_script("$262.createRealm()").unwrap_err().kind(),
        ExceptionKind::Limit
    );
    assert_eq!(r.evaluate_script("({ok: true}).ok").unwrap(), Boolean(true));
}

#[test]
fn shadow_realm_keeps_globals_and_callers_private() {
    for stress in [false, true] {
        let mut r = runtime(stress).into_realm();
        r.evaluate_script(
            r#"
            let isolated = new ShadowRealm();
            let callback = isolated.evaluate(`
                globalThis.count = 40;
                function check(fn) { return check.caller === null && fn(++count); }
                check
            `);
            function outer() { return callback(function add(n) {
                return add.caller === null && n + 1;
            }); }
        "#,
        )
        .unwrap();
        assert_eq!(r.evaluate_script("outer()").unwrap(), Number(42.));
        assert_eq!(
            r.evaluate_script(
                r#"
            isolated.evaluate("count") === 41 && typeof count === "undefined" &&
            isolated.evaluate("typeof $262") === "undefined" &&
            isolated.evaluate("Symbol.for('shared')") === Symbol.for("shared")
        "#
            )
            .unwrap(),
            Boolean(true)
        );
        for src in ["throw new SyntaxError()", "throw 42", "globalThis", "({})"] {
            let script = format!(
                "try {{ isolated.evaluate('{src}') }} catch (e) {{ e instanceof TypeError }}"
            );
            assert_eq!(r.evaluate_script(&script).unwrap(), Boolean(true));
        }
        assert_eq!(
            r.evaluate_script(
                r#"
            let pair = isolated.evaluate("function f(){return 7} f.x=3; () => f");
            let a = pair(), b = pair();
            a !== b && a() === 7 && a.x === undefined && !(a.hasOwnProperty("prototype"))
        "#
            )
            .unwrap(),
            Boolean(true)
        );
    }
}

#[test]
fn shadow_realm_cannot_catch_resource_limits() {
    let mut r = runtime(false).into_realm();
    let e = r
        .evaluate_script("try {new ShadowRealm().evaluate('while(true){}')} catch(e){42}")
        .unwrap_err();
    assert_eq!(e.kind(), ExceptionKind::Limit);
}

#[test]
fn nondecimal_fractional_numbers() {
    for stress in [false, true] {
        let mut realm = runtime(stress).into_realm();
        for (input, expected) in [
            ("(-12.375).toString(16)", "-c.6"),
            ("(0.1).toString(16)", "0.1999999999999a"),
            ("(0.1).toString(5)", "0.022222222222222222222223"),
            ("(0.5).toString(5)", "0.22222222222222222222223"),
            (
                "(0.25).toString(3)",
                "0.02020202020202020202020202020202021",
            ),
            ("(0.1).toString(36)", "0.3lllllllllm"),
            ("new Number(1.125).toString(2.9)", "1.001"),
            ("(1.9999999999999998).toString(16)", "1.fffffffffffff"),
            ("(-0).toString(2)", "0"),
            ("(Infinity).toString(2)", "Infinity"),
        ] {
            assert_eq!(
                realm.evaluate_script(input).unwrap(),
                ScriptValue::String(expected.into()),
                "{input}"
            );
        }
        assert_eq!(
            realm
                .evaluate_script("Number.MIN_VALUE.toString(2)")
                .unwrap(),
            ScriptValue::String(format!("0.{}1", "0".repeat(1073)))
        );
        assert_eq!(
            realm
                .evaluate_script("Number.MIN_VALUE.toString(16)")
                .unwrap(),
            ScriptValue::String(format!("0.{}4", "0".repeat(268)))
        );
    }
}

#[test]
fn native_iteration_releases_transient_results() {
    for source in [
        "Array.from(new Uint8Array(17000)).length === 17000",
        "Math.sumPrecise(new Uint8Array(17000)) === 0",
        "new Set(new Uint8Array(17000)).size === 1",
    ] {
        assert_eq!(
            runtime(false).into_realm().evaluate_script(source).unwrap(),
            Boolean(true),
            "{source}"
        );
    }
}

#[test]
fn callback_values_survive_collection_after_deletion() {
    let cases = [
        "class S extends Set {add(x){return super.add(x)}} let input={*[Symbol.iterator](){delete S.prototype.add; yield 7}}; new S(input).has(7)",
        "let entry={0:{x:42},get 1(){delete this[0];return 3}};new Map([entry]).keys().next().value.x===42",
        "let it={i:0,[Symbol.iterator](){return this},next(){delete this.next;let n=this.i++;return {get done(){return n>0},value:1}}}; new Set(it).has(1)",
        "let it={i:0,[Symbol.iterator](){return this},next(){delete this.next;let n=this.i++;return {get done(){return n>0},value:2}}}; Array.from(it)[0]===2",
        "let o={a:{x:3},get b(){delete this.a;return 2}};Object.values(o)[0].x===3",
        "let o={a:{x:3},get b(){delete this.a;return 2}};Object.entries(o)[0][1].x===3",
        "let t={raw:['a','b','c']};String.raw(t,{toString(){delete t.raw;return 'x'}},'y')==='axbyc'",
        "let p={[Symbol.match]:true,source:{toString(){delete p.flags;return 'a'}},flags:{toString(){return 'i'}}};new RegExp(p).test('A')",
        "let r=/x/g;r.constructor={[Symbol.species]:class extends RegExp{}};Object.defineProperty(r,'flags',{get(){delete r.constructor;return 'g'}});r[Symbol.matchAll]('x').next().value[0]==='x'",
        "let it={i:0,[Symbol.iterator](){return this},next(){delete this.next;let n=this.i++;return {get done(){return n>0},value:3}}}; Iterator.concat(it).next().value===3",
        "let it={i:0,next(){delete this.next;let n=this.i++;return {get done(){return n>0},value:4}}}; new Set().union({size:1,keys:()=>it,has:()=>false}).has(4)",
        "let proto={x:8};function C(){} C.prototype=proto;proto=null;Reflect.construct(RegExp,[{toString(){C.prototype=null;return 'a'}}],C).x===8",
        "class C {static {Object.preventExtensions(this)} static #x=1;static read(){return this.#x}} C.read()===1",
    ];
    let mut failures = Vec::new();
    for stress in [false, true] {
        for (i, src) in cases.iter().enumerate() {
            let result = runtime(stress).into_realm().evaluate_script(src);
            if !matches!(result, Ok(Boolean(true))) {
                failures.push((i, stress, result));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
fn array_from_close_propagates_limits() {
    let mut r = runtime(false).into_realm();
    let e=r.evaluate_script("let it={[Symbol.iterator](){return this}, next(){return {value:1}},return(){while(true){}}}; try {Array.from(it,()=>{throw 1})} catch(e){42}").unwrap_err();
    assert_eq!(e.kind(), ExceptionKind::Limit);
}

#[test]
fn bigint_complement_obeys_magnitude_limit() {
    for source in [
        "let high=1n<<262143n; ~(high | (high-1n))",
        "let high=1n<<262143n; (~(high | (high-1n))) << 1n",
        "1n << 262144n",
    ] {
        assert_eq!(
            runtime(false)
                .into_realm()
                .evaluate_script(source)
                .unwrap_err()
                .kind(),
            ExceptionKind::Limit
        );
    }
}

#[test]
fn array_like_conversion_and_proxy_key_order() {
    for stress in [false, true] {
        for source in [
            "Reflect.apply(x=>x,null,{length:{valueOf(){return 1}},0:42})===42",
            "let hit=false;let trap={0:1,get 1(){hit=true},length:2};try{Reflect.ownKeys(new Proxy({},{ownKeys(){return trap}}))}catch(e){!hit&&e instanceof TypeError}",
            "let hit=false;let trap={0:'x',1:'x',get 2(){hit=true;return 'y'},length:{valueOf(){return 3}}};try{Reflect.ownKeys(new Proxy({},{ownKeys(){return trap}}))}catch(e){hit&&e instanceof TypeError}",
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

#[test]
fn registered_host_names_preserve_nul() {
    let mut rt = runtime(true);
    let before = rt.stats.text_units;
    rt.register("a\0b", |_| Response::Primitive(Number(42.)))
        .unwrap();
    assert_eq!(rt.stats.text_units - before, 3);
    assert!(rt.register("a\0b", |_| Response::Argument(0)).is_err());
    assert_eq!(
        rt.into_realm()
            .evaluate_script(r#"globalThis["a\0b"]()"#)
            .unwrap(),
        Number(42.)
    );
}

#[test]
fn borrowed_generator_methods_resume_in_the_generators_realm() {
    for stress in [false, true] {
        let mut rt = runtime(stress);
        rt.install_test262_realms().unwrap();
        let mut r = rt.into_realm();
        assert_eq!(
            r.evaluate_script(
                r#"
            let child=$262.createRealm(), other=child.global;
            let g=child.evalScript("(function*(){yield Math.PI;yield Object;return Array})()");
            let methods=(function*(){})();
            let first=methods.next.call(g), second=g.next(), last=methods.next.call(g);
            first.value===Math.PI && Object.getPrototypeOf(first)===other.Object.prototype &&
            second.value===other.Object && last.value===other.Array && last.done &&
            Object.getPrototypeOf(last)===Object.prototype
        "#
            )
            .unwrap(),
            Boolean(true)
        );
        assert_eq!(
            r.evaluate_script(
                r#"
            let fail=child.evalScript("(function*(){null.x})()");
            try { methods.next.call(fail) } catch(e) {
                e instanceof other.TypeError && !(e instanceof TypeError) && fail.next().done
            }
        "#
            )
            .unwrap(),
            Boolean(true)
        );
    }
}

#[test]
fn computed_references_defer_coercion_and_reuse_the_read_key() {
    for stress in [false, true] {
        for src in [
            "let log=[],o={},k={toString(){log.push('key');return 'x'}};o[k]=(log.push('rhs'),42);o.x===42&&log.join()==='rhs,key'",
            "let log=[],o={x:3},k={toString(){log.push('key');return 'x'}};o[k]+=(log.push('rhs'),2);o.x===5&&log.join()==='key,rhs'",
            "let i=0,k={toString(){throw 2}};try{null[k]=++i}catch(e){i===1&&e instanceof TypeError}",
            "let k={toString(){return 'x'}};class B{set x(v){this.y=v}}class C extends B{m(){[super[k]]=[42];return this.y}} new C().m()===42",
            "let o={x:1},k={toString(){return 'x'}};delete o[k] && !('x' in o)",
            "let o={},k={toString(){return 'x'}};function* g(){o[k]=yield 1}let it=g();it.next();it.next(4);o.x===4",
        ] {
            assert_eq!(
                runtime(stress).into_realm().evaluate_script(src).unwrap(),
                Boolean(true),
                "{src}"
            );
        }
    }
}

#[test]
fn discarded_realms_release_cells_and_retained_wrappers_keep_intrinsics() {
    let rt = runtime(false);
    let monitor = rt.monitor();
    let initial = monitor.stats().live_cells;
    let mut r = rt.into_realm();
    r.evaluate_script(r#"let keep = new ShadowRealm().evaluate("let n = 39; globalThis.Array = null; () => { n++; return [n].map(x=>x+1)[0] }")"#).unwrap();
    for _ in 0..24 {
        r.evaluate_script(r#"new ShadowRealm().evaluate("Symbol.for('shared')");"#)
            .unwrap();
    }
    assert_eq!(r.evaluate_script("keep()").unwrap(), Number(41.));
    assert_eq!(r.evaluate_script("keep()").unwrap(), Number(42.));
    r.evaluate_script("keep = null").unwrap();
    assert!(
        monitor.stats().live_cells <= initial + 3,
        "{:?}",
        monitor.stats()
    );
}

#[test]
fn failed_realm_setup_releases_unpublished_intrinsics() {
    for host in [false, true] {
        let mut rt = runtime(false);
        let before = rt.heap.len();
        rt.limits.entries = rt.stats.entries + if host { 4 } else { 1 };
        let result = if host {
            rt.create_test_realm()
        } else {
            rt.shadow_builtin(
                "ShadowRealm",
                V::Undefined,
                &[],
                Some(rt.intrinsic("ShadowRealm").unwrap()),
            )
        };
        assert!(matches!(result, Err(Fault::Limit(_))));
        rt.temporary.clear();
        assert_eq!(rt.heap.realm, 0);
        assert!(rt.realms.iter().all(Option::is_none));
        rt.collect(&[]);
        assert_eq!(rt.heap.len(), before);
    }
}

#[test]
fn class_evaluation_resumes_at_heritage_and_each_key() {
    for stress in [false, true] {
        for src in [
            "function* g(){class C extends (yield 1){ [yield 2](){return 3} } return C} let i=g();class B{} i.next().value===1 && i.next(B).value===2 && new (i.next('m').value)().m()===3",
            "let n=0;function* g(){return class { #x=4; #f(){return this.#x} [++n](){return this.#f()} static [yield 1]=++n; [yield 2]=++n }} let i=g();i.next();i.next('s');let before=n,C=i.next('f').value,c=new C();before===1&&C.s===2&&c.f===3&&c[1]()===4",
            "let n=0;function* g(){try{class C{[yield 1](){} static x=++n}}finally{n+=2}} let i=g();i.next();i.return(9).value===9&&n===2",
        ] {
            assert_eq!(
                runtime(stress).into_realm().evaluate_script(src).unwrap(),
                Boolean(true),
                "{src}"
            );
        }
    }
}

#[test]
fn named_defaults_for_in_initializers_and_eval_hashbangs() {
    for stress in [false, true] {
        for src in [
            "function f(x=function(){},y=()=>0,z=class {static n=this.name}){return x.name+y.name+z.n} f()==='xyz'",
            "function f(x=function g(){}){return x.name} f()==='g'&&f(function h(){})==='h'",
            "let a=0;for(var x=++a in (a*=2,{})){} x===1&&a===2",
            "function* g(){for(var x=yield 1 in {}){}return x}let i=g();i.next().value===1&&i.next(42).value===42",
            r#"function f(){'use strict';return eval('#!/bin/js\n42')} f()===42"#,
            r#"function f(){'use strict';return eval('#!x\u2028var y=1')} f()===undefined&&typeof y==='undefined'"#,
            r#"function f(){'use strict';return eval('#!x')} f()===undefined"#,
        ] {
            assert_eq!(
                runtime(stress).into_realm().evaluate_script(src).unwrap(),
                Boolean(true),
                "{src}"
            );
        }
    }
}

#[test]
fn cleanup_waits_for_admission_and_excludes_hook_time() {
    let mut rt = runtime(true);
    let setup = "let hits=0,reg=new FinalizationRegistry(v=>{hits+=v;throw 1});reg.register({},2)";
    assert!(matches!(rt.run(setup, false, &mut || {}), Run::Ran(Ok(_))));
    let max = rt.limits.nested_callbacks;
    rt.limits.nested_callbacks = 0;
    assert!(matches!(rt.checkpoint(),Err(e) if e.kind()==ExceptionKind::Limit));
    let hits = |r: &mut Runtime| match r.run("hits", false, &mut || {}) {
        Run::Ran(Ok(c)) => c.value,
        _ => panic!("could not read cleanup counter"),
    };
    assert_eq!(hits(&mut rt), Number(0.));
    rt.limits.nested_callbacks = max;
    rt.started -= rt.limits.timeout;
    rt.checkpoint().unwrap();
    assert_eq!(hits(&mut rt), Number(2.));
    rt.checkpoint().unwrap();
    assert_eq!(rt.into_realm().evaluate_script("hits").unwrap(), Number(2.));
}

#[test]
fn live_function_keeps_weakly_observed_template_identity() {
    let mut realm = runtime(true).into_realm();
    realm
        .evaluate_script("function run(){return (s=>s)\u{60}abc\u{60}} let weak=new WeakRef(run())")
        .unwrap();
    realm.evaluate_script("0").unwrap();
    assert_eq!(
        realm.evaluate_script("weak.deref()===run()").unwrap(),
        Boolean(true)
    );
}

#[test]
fn regexp_dynamic_lone_surrogates_keep_backslash_parity() {
    for src in [
        r"new RegExp('\\'+'\uD800').test('\uD800')",
        r"try{new RegExp('\\'+'\uD800','u');false}catch(e){e instanceof SyntaxError}",
        r"new RegExp('\\\\uD800','u').test('\\uD800')",
        r"new RegExp('\\\\'+'\uD800','u').test('\\'+'\uD800')",
    ] {
        assert_eq!(
            runtime(true).into_realm().evaluate_script(src).unwrap(),
            Boolean(true),
            "{src}"
        );
    }
}

#[test]
fn private_extensibility_proposal_is_explicit_and_checks_method_group_once() {
    for proposal in [false, true] {
        let mut rt = runtime(true);
        if proposal {
            rt.enable_private_extensibility_proposal();
        }
        let mut realm = rt.into_realm();
        let src = "class A {constructor(o){return o}} class B extends A {#x=3; static read(o){return o.#x}} try{B.read(new B(Object.preventExtensions({})))}catch(e){e instanceof TypeError}";
        assert_eq!(
            realm.evaluate_script(src).unwrap(),
            if proposal { Boolean(true) } else { Number(3.) }
        );
        let proxy = "let count=0,p=new Proxy({},{isExtensible(){count++;return true}});class C extends A{#m(){} #n(){} #a; #b;} new C(p); count";
        assert_eq!(
            realm.evaluate_script(proxy).unwrap(),
            Number(if proposal { 3. } else { 0. })
        );
    }
}

#[test]
fn locale_scripts_magnitudes_and_primary_time_zones() {
    for src in [
        "['pa','pa-PK','pa-Arab-PK'].every(l=>[0,1,2].map(n=>new Intl.PluralRules(l).select(n)).join()==='one,one,other')",
        "new Intl.DateTimeFormat('ff-Adlm-GH').resolvedOptions().numberingSystem==='adlm'",
        "let f=l=>new Intl.DateTimeFormat(l,{weekday:'short'}).format(0); f('zh-HK')===f('zh-Hant-HK')&&f('pa-PK')===f('pa-Arab-PK')",
        "let f=t=>new Intl.DateTimeFormat('en',{timeZone:t}).resolvedOptions().timeZone;f('asia/calcutta')==='Asia/Kolkata'&&f('Etc/GMT')==='UTC'&&f('Atlantic/Jan_Mayen')==='Arctic/Longyearbyen'&&f('Europe/Bratislava')==='Europe/Bratislava'&&f('+03')==='+03:00'",
        "let zones=Intl.supportedValuesOf('timeZone');['Factory','CST6CDT','EST5EDT','MST7MDT','PST8PDT'].every(n=>zones.includes(n))",
        "let f=new Intl.NumberFormat('sw',{notation:'compact',compactDisplay:'long'});f.format(1000)==='elfu 1'&&f.format(100000)==='elfu 100'",
        "let f=new Intl.NumberFormat('ne-u-nu-latn',{notation:'compact',compactDisplay:'long'});f.format(1e6)==='10 लाख'&&f.format(1e7)==='1 करोड'",
        "let f=new Intl.NumberFormat('bn-u-nu-latn',{notation:'compact',useGrouping:false});f.format(1e10).startsWith('1000')&&f.format(1e11).startsWith('10000')",
    ] {
        assert_eq!(
            runtime(true).into_realm().evaluate_script(src).unwrap(),
            Boolean(true),
            "{src}"
        );
    }
}

#[test]
fn long_argument_lists_survive_suspension_and_collection() {
    let mut rt = runtime(true);
    rt.register("gc", |cb| {
        cb.collect();
        Response::Primitive(Undefined)
    })
    .unwrap();
    let src = format!(
        "function* g(){{return Array({{x:4}},{}{{y:8}},yield 1,...[{{z:3}}],gc())}}let i=g();i.next();gc();let a=i.next(7).value;a[0].x+a[65].y+a[66]+a[67].z",
        "0,".repeat(64)
    );
    assert_eq!(rt.into_realm().evaluate_script(&src).unwrap(), Number(22.));
    let src = format!("Math.max({}42)", "1,".repeat(16_000));
    assert_eq!(
        runtime(false).into_realm().evaluate_script(&src).unwrap(),
        Number(42.)
    );
}

#[test]
fn group_by_retains_values_across_callback_and_key_coercion() {
    let src = "let r={value:{x:42}},n=0,it={[Symbol.iterator](){return this},next(){return n++?{done:true}:r}};Object.groupBy(it,()=>{delete r.value;return {[Symbol.toPrimitive](){gc();return 'a'}}}).a[0].x";
    let mut rt = runtime(true);
    rt.register("gc", |cb| {
        cb.collect();
        Response::Primitive(Undefined)
    })
    .unwrap();
    assert_eq!(rt.into_realm().evaluate_script(src).unwrap(), Number(42.));
}

#[test]
fn reference_order_with_super_and_loop_heads() {
    for stress in [false, true] {
        for src in [
            "class C extends null{m(){delete super.x}}try{C.prototype.m()}catch(e){e instanceof ReferenceError}",
            "let n=0,k={toString(){n++;return 'x'}};class C{m(){delete super[k]}}try{new C().m()}catch(e){e instanceof ReferenceError&&n===0}",
            "var x=0;const o={x:42};with(o){for(var x=(delete o.x,1) in {}){} }x===0&&o.x===1",
            "let i=0,o={a:2},k={toString(){return ++i===1?'a':'b'}};o[k]++;i===1&&o.a===3",
            "let i=0,o={a:2},k={toString(){return ++i===1?'a':'b'}};o[k]&&=4;i===1&&o.a===4",
            "let i=0,o={},k={[Symbol.toPrimitive](){i++;return Symbol()}};function* g(){o[k]??=yield 1}let it=g();it.next();it.next(3);i===1&&o[Object.getOwnPropertySymbols(o)[0]]===3",
        ] {
            assert_eq!(
                runtime(stress).into_realm().evaluate_script(src).unwrap(),
                Boolean(true),
                "{src}"
            );
        }
    }
}
