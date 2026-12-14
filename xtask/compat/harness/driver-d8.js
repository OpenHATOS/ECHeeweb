// d8.file.execute loads a classic Script in the current realm. Keep the
// harness helpers local so global declarations in either file cannot hide them.
if (arguments.length !== 2) throw new Error("expected test and prelude");
(function (test, prelude, execute, report, stringify) {
  function fail(stage, error) {
    report('@@STAGE ' + stage + ' throw ' + stringify({
      ctor: error && error.constructor ? error.constructor.name : null
    }));
  }
  try { execute(prelude); }
  catch (e) { fail('prelude', e); return; }
  report('@@STAGE prelude ok');
  // This API does not distinguish a parse error from an evaluation error.
  try { execute(test); }
  catch (e) { fail('parse-or-evaluate', e); return; }
  report('@@STAGE parse-or-evaluate ok');
  report('@@DONE {}');
})(arguments[0], arguments[1], d8.file.execute, print, JSON.stringify);
