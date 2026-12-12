import assert from "node:assert/strict";
import { EventEmitter } from "node:events";
import { mkdtempSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import { createBashToolDefinition } from "@earendil-works/pi-coding-agent";
import host, { type BashHook, HOOKS_EVENT, bashTool } from "./index.ts";

const tmp = () => mkdtempSync(path.join(os.tmpdir(), "pi-bash-"));

function fakePi(settings = {}) {
	const bus = new EventEmitter();
	const handlers: Record<string, Function> = {};
	const tools: any[] = [];
	const pi = {
		on: (event: string, h: Function) => {
			handlers[event] = h;
		},
		registerTool: (t: any) => tools.push(t),
		getSettings: () => settings,
		events: {
			emit: (channel: string, data: unknown) => bus.emit(channel, data),
			on: (channel: string, h: (data: any) => void) => bus.on(channel, h),
		},
	};
	const start = (cwd = tmp()) => handlers.session_start({ reason: "startup" }, { cwd });
	return { pi: pi as any, tools, start };
}

const hookExtension = (hook: BashHook) => (pi: any) => pi.events.on(HOOKS_EVENT, (add: (h: BashHook) => void) => add(hook));

const sequential: BashHook = { definition: (d) => ({ ...d, executionMode: "sequential" }) };

async function run(definition: any, command: string, opts: { timeout?: number; signal?: AbortSignal } = {}) {
	try {
		const r = await definition.execute("id", { command, timeout: opts.timeout }, opts.signal, undefined, undefined);
		return { text: r.content[0].text, exit: r.structuredContent.exit_code };
	} catch (err) {
		return { error: (err as Error).message };
	}
}

for (const order of ["host first", "hook first"]) {
	test(`hooks are collected whichever extension loads first (${order})`, () => {
		const f = fakePi();
		const extensions = [host, hookExtension(sequential)];
		if (order === "hook first") extensions.reverse();
		for (const e of extensions) e(f.pi);
		f.start();
		assert.equal(f.tools.length, 1);
		assert.equal(f.tools[0].name, "bash");
		assert.equal(f.tools[0].executionMode, "sequential");
	});
}

test("each session collects the hooks afresh", () => {
	const f = fakePi();
	host(f.pi);
	hookExtension(sequential)(f.pi);
	f.start();
	f.start();
	assert.equal(f.tools.length, 2);
	assert.equal(f.tools[1].executionMode, "sequential");
});

test("with no hooks, bash is Pi's own with the shell settings", async () => {
	const cwd = tmp();
	const settings = { shellCommandPrefix: "greeting=hello" };
	const f = fakePi(settings);
	host(f.pi);
	f.start(cwd);
	const ours = f.tools[0];
	const pis = createBashToolDefinition(cwd, { commandPrefix: settings.shellCommandPrefix });
	const props = (d: any) => Object.fromEntries(Object.entries(d).filter(([, v]) => typeof v !== "function"));
	assert.deepEqual(props(ours), props(pis));
	for (const command of ['echo "$greeting from $PWD"', "exit 3", "kill -TERM $$"]) {
		assert.deepEqual(await run(ours, command), await run(pis, command));
	}
	assert.deepEqual(await run(ours, "echo $greeting"), { text: "hello\n", exit: 0 });
});

test("a definition hook changes what is registered", () => {
	const def = bashTool(tmp(), {}, [sequential, { definition: (d) => ({ ...d, label: "shell" }) }]);
	assert.equal(def.executionMode, "sequential");
	assert.equal(def.label, "shell");
});

test("spawn hooks wrap the shell in order, and the command keeps its result", async () => {
	const cwd = tmp();
	const seen: any[] = [];
	const wrap =
		(name: string): BashHook => ({
			spawn: (s) => {
				seen.push({ ...s, env: undefined });
				return { ...s, program: "env", args: [`${name}=1`, s.program, ...s.args] };
			},
		});
	const def = bashTool(cwd, { shellCommandPrefix: "greeting=hello" }, [wrap("FIRST"), wrap("SECOND")]);
	assert.deepEqual(await run(def, 'echo "$greeting $FIRST $SECOND $PWD"'), { text: `hello 1 1 ${cwd}\n`, exit: 0 });
	assert.equal(seen[0].args.at(-1), "-c");
	assert.equal(seen[1].program, "env");
	assert.deepEqual(await run(def, "exit 3"), { text: "(no output)\n\nCommand exited with code 3", exit: 3 });
	assert.deepEqual(await run(def, "kill -TERM $$"), { text: "(no output)\n\nCommand exited with code 143", exit: 143 });
});

test("a spawn hook can change the working directory and environment", async () => {
	const cwd = tmp();
	const def = bashTool(tmp(), {}, [{ spawn: (s) => ({ ...s, cwd, env: { ...s.env, HOOKED: "yes" } }) }]);
	assert.deepEqual(await run(def, 'echo "$HOOKED $PWD"'), { text: `yes ${cwd}\n`, exit: 0 });
});

test("timeouts and aborts kill a hooked command and what it started", async () => {
	const def = bashTool(tmp(), {}, [{ spawn: (s) => ({ ...s, program: "env", args: [s.program, ...s.args] }) }]);
	const started = performance.now();
	const timedOut = await run(def, "sleep 30 & sleep 30", { timeout: 0.5 });
	assert.match(timedOut.error!, /Command timed out after 0.5 seconds/);
	const controller = new AbortController();
	setTimeout(() => controller.abort(), 500);
	const aborted = await run(def, "sleep 30 & sleep 30", { signal: controller.signal });
	assert.match(aborted.error!, /Command aborted/);
	assert.ok(performance.now() - started < 10_000);
});
