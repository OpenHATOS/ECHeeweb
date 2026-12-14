(function (report, stringify, drain) {
  if (scriptArgs.length !== 2) throw new Error('expected test and prelude');
  const test = scriptArgs[0];
  const mode = test.split('/').at(-2);
  const module = mode.includes('module');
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
  try {
    evaluate(read(scriptArgs[1]));
    if (asyncTest) drain();
  }
  catch (e) { fail('prelude', e); return; }
  if (failed || completions !== 0) {
    report('@@STAGE prelude throw {"ctor":"Test262Error"}');
    return;
  }
  report('@@STAGE prelude ok');
  let unit;
  try { unit = module ? parseModule(read(test), test) : compileToStencil(read(test)); }
  catch (e) { fail('parse-root', e); return; }
  report('@@STAGE parse-root ok');
  if (module) {
    try {
      // Load the root from disk so relative imports have a referrer.
      unit = parseModule("import " + stringify(test) + ";");
      moduleLoadAndLink(unit);
    } catch (e) { fail('resolution', e); return; }
    report('@@STAGE resolution ok');
  }
  try {
    if (module) {
      let settled = false;
      let rejected = false;
      let error;
      moduleEvaluate(unit).then(
        () => { settled = true; },
        e => { rejected = true; error = e; }
      );
      drain();
      if (rejected) throw error;
      if (!settled) return;
    } else {
      evalStencil(unit);
    }
  } catch (e) { fail('evaluate', e); return; }
  report('@@STAGE evaluate ok');
  try { drain(); }
  catch (e) { fail('jobs', e); return; }
  if (asyncTest && (failed || completions !== 1)) {
    report('@@STAGE jobs throw {"ctor":"Test262Error"}');
    return;
  }
  report('@@STAGE jobs ok');
  report('@@DONE {}');
})(print, JSON.stringify, drainJobQueue);
