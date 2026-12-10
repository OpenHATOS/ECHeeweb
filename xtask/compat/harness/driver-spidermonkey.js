// The driver accepts a test script and a separate prelude.
(function () {
  if (scriptArgs.length !== 2) throw new Error('expected test and prelude');
  function fail(stage, error) {
    print('@@STAGE ' + stage + ' throw ' + JSON.stringify({
      ctor: error && error.constructor ? error.constructor.name : null
    }));
  }
  try { evaluate(read(scriptArgs[1])); }
  catch (e) { fail('prelude', e); return; }
  print('@@STAGE prelude ok');
  let stencil;
  try { stencil = compileToStencil(read(scriptArgs[0])); }
  catch (e) { fail('parse-root', e); return; }
  print('@@STAGE parse-root ok');
  try { evalStencil(stencil); }
  catch (e) { fail('evaluate', e); return; }
  print('@@STAGE evaluate ok');
  try { drainJobQueue(); }
  catch (e) { fail('jobs', e); return; }
  print('@@STAGE jobs ok');
  print('@@DONE {}');
})();
