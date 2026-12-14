// A pending promise job must keep its callback and captured object alive.
(function () {
  const read = (function () {
    const root = { value: 42 };
    root.self = root;
    return () => root.self.value;
  })();
  Promise.resolve().then(() => {
    gc();
    if (read() !== 42) throw new Error('lost closure root');
  }).then(() => print('Test262:AsyncTestComplete'),
          () => print('Test262:AsyncTestFailure:Error: lost root'));
})();
gc();
