// Each invocation runs in a fresh process. Keep protocol output private.
if (arguments.length !== 2) throw new Error("expected test and prelude");
(function (test, prelude, execute, report, stringify, later) {
  const mode = test.split('/').at(-2);
  const asyncTest = mode.includes('async');
  let completions = 0;
  let failed = false;
  if (asyncTest) globalThis.print = function (message) {
    if (message === 'Test262:AsyncTestComplete') ++completions;
    if (String(message).startsWith('Test262:AsyncTestFailure:')) failed = true;
  };
  function fail(stage, error) {
    report('@@STAGE ' + stage + ' throw ' + stringify({
      ctor: error && error.constructor ? error.constructor.name : null
    }));
  }
  function complete() {
    report('@@STAGE parse-or-evaluate ok');
    if (!asyncTest) { report('@@DONE {}'); return; }
    // d8 drains the microtask queue before this task.
    later(function () {
      if (failed || completions !== 1) {
        report('@@STAGE jobs throw {"ctor":"Test262Error"}');
      } else {
        report('@@DONE {}');
      }
    }, 0);
  }
  try { execute(prelude); }
  catch (e) { fail('prelude', e); return; }
  function startTest() {
    if (failed || completions !== 0) {
      report('@@STAGE prelude throw {"ctor":"Test262Error"}');
      return;
    }
    report('@@STAGE prelude ok');
    // Neither API distinguishes a parse error from an evaluation error.
    if (mode.includes('module')) {
      import(test).then(complete, e => fail('parse-or-evaluate', e));
      return;
    }
    try { execute(test); }
    catch (e) { fail('parse-or-evaluate', e); return; }
    complete();
  }
  // Reject premature completion after prelude microtasks have drained.
  if (asyncTest) later(startTest, 0);
  else startTest();
})(arguments[0], arguments[1], d8.file.execute, print, JSON.stringify, setTimeout);
