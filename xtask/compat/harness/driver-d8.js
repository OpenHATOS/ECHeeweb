// d8 exposes no verified parse-only stage. A combined stage cannot classify negatives.
(function () {
  if (arguments.length !== 2) throw new Error('expected test and prelude');
  function fail(stage, error) {
    print('@@STAGE ' + stage + ' throw ' + JSON.stringify({
      ctor: error && error.constructor ? error.constructor.name : null
    }));
  }
  try { (0, eval)(read(arguments[1])); }
  catch (e) { fail('prelude', e); return; }
  print('@@STAGE prelude ok');
  try { (0, eval)(read(arguments[0])); }
  catch (e) { fail('parse-or-evaluate', e); return; }
  print('@@STAGE parse-or-evaluate ok');
  print('@@DONE {}');
}).apply(null, arguments);
