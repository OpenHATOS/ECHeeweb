((query, getText, setText, getRect) => {
    const elements = new Map();
    class Element {
        #id;
        constructor(id) { this.#id = id; }
        getBoundingClientRect() {
            const [x, y, width, height] = getRect(this.#id);
            return { x, y, width, height, left: x, top: y, right: x + width, bottom: y + height };
        }
        get textContent() { return getText(this.#id); }
        addEventListener(type, handler) {
            if (typeof handler !== "function") return;
            (this.listeners[type] ??= new Set()).add(handler);
        }
        removeEventListener(type, handler) { this.listeners[type]?.delete(handler); }
        listeners = Object.create(null);
        set textContent(value) { setText(this.#id, value == null ? "" : String(value)); }
    }
    Object.defineProperty(globalThis, "document", {
        value: Object.freeze({
            querySelector(selector) {
                const id = query(String(selector));
                if (id === null) return null;
                if (!elements.has(id)) elements.set(id, new Element(id));
                return elements.get(id);
            }
        })
    });
    Object.defineProperty(globalThis, "__echeewebDispatch", {
        value(id, type) {
            const target = elements.get(id);
            if (!target) return;
            const event = { type, target, currentTarget: target };
            if (typeof target["on" + type] === "function") target["on" + type](event);
            for (const handler of target.listeners[type] ?? []) handler.call(target, event);
        }
    });
    Object.defineProperty(globalThis, "window", { value: globalThis });
})(globalThis.__query, globalThis.__getText, globalThis.__setText, globalThis.__rect);
delete globalThis.__rect;
delete globalThis.__query;
delete globalThis.__getText;
delete globalThis.__setText;

// These values describe this browser and do not expose host-specific settings.
Object.defineProperty(globalThis, "navigator", {
    value: Object.freeze({ userAgent: "ECHeeweb/0.1", language: "en", languages: Object.freeze(["en"]) })
});

(() => {
    const timers = new Map();
    let nextId = 0;
    const now = Date.now.bind(Date);
    const origin = now();
    let clock = 0;
    const monotonicNow = () => (clock = Math.max(clock, now() - origin));
    Object.defineProperties(globalThis, {
        performance: { value: Object.freeze({ now: monotonicNow, timeOrigin: origin }) },
        setTimeout: { value(callback, delay = 0, ...args) {
            if (typeof callback !== "function") throw new TypeError("Expected a timer callback");
            if (timers.size >= 256) throw new RangeError("Page timer limit reached");
            const id = ++nextId;
            const milliseconds = Math.max(0, Math.min(2147483647, Number(delay) || 0));
            timers.set(id, { callback, args, deadline: monotonicNow() + milliseconds });
            return id;
        }},
        clearTimeout: { value(id) { timers.delete(Number(id)); }},
        __echeewebTimerTick: { value() {
            const now = monotonicNow();
            let budget = 16;
            for (const [id, timer] of Array.from(timers)) {
                if (timer.deadline > now || !timers.delete(id)) continue;
                timer.callback.apply(globalThis, timer.args);
                if (--budget === 0) break;
            }
        }}
    });
})();
