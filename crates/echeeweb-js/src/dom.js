((query, getText, setText, getRect, byId, setAttr, readLocation, navigate) => {
    const elements = new Map();
    class Element {
        #id;
        constructor(id) { this.#id = id; }
        setAttribute(name, value) { setAttr(this.#id, String(name), String(value)); }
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
    function elementFor(id) {
        if (id === null) return null;
        if (!elements.has(id)) elements.set(id, new Element(id));
        return elements.get(id);
    }
    const location = {
        assign(url) { navigate(String(url), false); },
        replace(url) { navigate(String(url), true); },
        toString() { return this.href; }
    };
    const locationFields = ["href", "origin", "protocol", "host", "hostname", "port", "pathname", "search", "hash"];
    for (let index = 0; index < locationFields.length; index++) {
        Object.defineProperty(location, locationFields[index], {
            get() { return readLocation()[index]; },
            set: index === 0 ? function (url) { navigate(String(url), false); } : undefined
        });
    }
    const locationProperty = {
        get() { return location; },
        set(url) { navigate(String(url), false); }
    };
    Object.defineProperty(globalThis, "location", locationProperty);
    Object.defineProperty(globalThis, "document", {
        value: Object.freeze(Object.defineProperty({
            querySelector(selector) { return elementFor(query(String(selector))); },
            getElementById(name) { return elementFor(byId(String(name))); }
        }, "location", locationProperty))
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
})(globalThis.__query, globalThis.__getText, globalThis.__setText, globalThis.__rect, globalThis.__byId, globalThis.__setAttr, globalThis.__location, globalThis.__navigate);
delete globalThis.__location;
delete globalThis.__navigate;
delete globalThis.__byId;
delete globalThis.__setAttr;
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
