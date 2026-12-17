// Deterministic trace for classic scripts in Boacam, V8 and SpiderMonkey.
const trace = [];
const thenable = {
    get then() {
        trace.push("get");
        return resolve => {
            trace.push("assimilate");
            resolve(3);
            resolve(4);
        };
    }
};
async function* sequence() {
    trace.push("generator");
    yield await Promise.resolve(1);
    return 2;
}
const iterator = sequence();
const first = iterator.next().then(r => trace.push("yield " + r.value));
const second = iterator.next().then(r => trace.push("return " + r.value));
const adopted = Promise.resolve(thenable).then(n => trace.push("resolved " + n));
const recovered = (async () => {
    try {
        await Promise.reject("reason");
    } catch (e) {
        trace.push("caught " + e);
    } finally {
        trace.push("finally");
    }
})();
trace.push("sync");
Promise.all([first, second, adopted, recovered]).then(() => print(trace.join(", ")));
