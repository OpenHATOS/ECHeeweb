((query, getText, setText) => {
    const elements = new Map();
    class Element {
        #id;
        constructor(id) { this.#id = id; }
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
})(globalThis.__query, globalThis.__getText, globalThis.__setText);
delete globalThis.__query;
delete globalThis.__getText;
delete globalThis.__setText;
