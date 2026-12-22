import assert from "node:assert/strict";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, statSync, symlinkSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import type { Decision, ReviewRequest } from "./approver.ts";
import { type Deps, MODEL, MODEL_EVENT, MODEL_FLAG, ROOT_EVENT, ROOT_FLAG, STOPPED, insideDir, makeScratchpad, register } from "./index.ts";

const tmp = () => mkdtempSync(path.join(os.tmpdir(), "pi-permissions-"));

const decision = (outcome: Decision["outcome"], reason = outcome): Decision => ({
	outcome,
	reason,
	risk_level: "low",
	user_authorization: "medium",
});

function harness(opts: { verdicts?: Decision[]; policyDenies?: (cmd: string) => string | undefined; flags?: Record<string, string>; branch?: any[] } = {}) {
	const cwd = tmp();
	const sessionFile = path.join(tmp(), "root.jsonl");
	const logFile = sessionFile.replace(/\.jsonl$/, "/permissions.jsonl");
	const scratchRoot = path.join(tmp(), "scratch");
	const calls: string[] = [];
	const reviews: { req: ReviewRequest; baseline: unknown; model: string }[] = [];
	const flagDefaults: Record<string, unknown> = {};
	const verdicts = [...(opts.verdicts ?? [])];
	const handlers: Record<string, Function> = {};
	const appended: any[] = [];
	const emitted: any[] = [];
	const tools: any[] = [];
	const branch: any[] = opts.branch ?? [{ type: "message", message: { role: "user", content: "do the task" } }];
	const deps: Deps = {
		async agentPolicy(call) {
			calls.push(`agent-policy ${(call.input as any).command}`);
			return opts.policyDenies?.((call.input as any).command);
		},
		async review(req, baseline, model) {
			calls.push(`review ${req.call.tool}`);
			reviews.push({ req, baseline, model });
			return { decision: verdicts.shift() ?? decision("approve_once"), ms: 42, toolCalls: [{ tool: "read", args: {} }], usage: { input: 1, output: 2, cacheRead: 3, cacheWrite: 4 } };
		},
		async baseline(dir) {
			calls.push(`baseline ${dir}`);
			return { repo: dir, commit: "c0ffee" };
		},
		scratchRoot,
		policySha256: "hash",
	};
	const pi = {
		registerFlag(name: string, options: { default?: unknown }) {
			flagDefaults[name] = options.default;
		},
		registerTool: (t: any) => tools.push(t),
		getFlag: (name: string) => opts.flags?.[name] ?? flagDefaults[name],
		on: (event: string, h: Function) => {
			handlers[event] = h;
		},
		appendEntry(customType: string, data: unknown) {
			const entry = { type: "custom", customType, data };
			appended.push(entry);
			branch.push(entry);
		},
		events: { emit: (channel: string, data: unknown) => emitted.push([channel, data]), on() {} },
	};
	register(pi as any, deps);
	const ctx = {
		cwd,
		signal: undefined,
		sessionManager: {
			getBranch: () => branch,
			getSessionFile: () => sessionFile,
			getSessionId: () => "own-session",
		},
	};
	const start = () => handlers.session_start({ reason: "startup" }, ctx);
	const tool = (toolName: string, input: unknown) => handlers.tool_call({ toolName, input }, ctx);
	const log = () =>
		readFileSync(logFile, "utf8")
			.trim()
			.split("\n")
			.map((l) => JSON.parse(l));
	return { cwd, sessionFile, logFile, scratchRoot, tools, calls, reviews, appended, emitted, branch, start, tool, log, handlers, ctx };
}

test("read-only built-ins and edits inside the cwd skip review", async () => {
	const h = harness();
	await h.start();
	for (const t of ["read", "grep", "find", "ls"]) assert.equal(await h.tool(t, { path: "/etc/passwd" }), undefined);
	assert.equal(await h.tool("edit", { path: "src/a.ts", edits: [] }), undefined);
	assert.equal(await h.tool("write", { path: path.join(h.cwd, "new/dir/b.ts"), content: "" }), undefined);
	assert.deepEqual(h.calls, [`baseline ${h.cwd}`]);
	assert.deepEqual(
		h.log().map((r) => [r.tool, r.layer, r.outcome]),
		[
			["read", "builtin-readonly", "allow"],
			["grep", "builtin-readonly", "allow"],
			["find", "builtin-readonly", "allow"],
			["ls", "builtin-readonly", "allow"],
			["edit", "cwd-edit", "allow"],
			["write", "cwd-edit", "allow"],
		],
	);
});

test("edits outside the cwd and other tools go to the approver", async () => {
	const h = harness({ verdicts: [decision("deny", "outside")] });
	await h.start();
	assert.deepEqual(await h.tool("write", { path: "../escape.txt", content: "" }), { block: true, reason: "outside", terminate: undefined });
	assert.equal(await h.tool("web_search", { query: "x" }), undefined);
	assert.deepEqual(h.calls.slice(1), ["review write", "review web_search"]);
});

test("insideDir follows symlinks", () => {
	const cwd = tmp();
	const outside = tmp();
	symlinkSync(outside, path.join(cwd, "link"));
	symlinkSync(path.join(outside, "missing"), path.join(cwd, "dangling"));
	mkdirSync(path.join(cwd, "sub"));
	assert.equal(insideDir("sub/x", cwd, cwd), true);
	assert.equal(insideDir("link/x", cwd, cwd), false);
	assert.equal(insideDir("dangling", cwd, cwd), false);
	assert.equal(insideDir(".", cwd, cwd), false);
	assert.equal(insideDir("..foo", cwd, cwd), true);
	assert.equal(insideDir(undefined, cwd, cwd), false);
});

test("insideDir resolves paths as Pi's file tools do", () => {
	const cwd = tmp();
	assert.equal(insideDir(`file://${cwd}/x`, cwd, cwd), true);
	assert.equal(insideDir("file:///etc/x", cwd, cwd), false);
	assert.equal(insideDir("@x", cwd, cwd), true);
	assert.equal(insideDir("~/x", cwd, cwd), false);
});

test("bash runs agent-policy, then session grants, then the approver", async () => {
	const h = harness({
		verdicts: [decision("approve_session", "safe"), decision("approve_once")],
		policyDenies: (cmd) => (cmd.startsWith("nix build") ? "use --no-link" : undefined),
	});
	await h.start();
	assert.deepEqual(await h.tool("bash", { command: "nix build '.#x'" }), { block: true, reason: "use --no-link", terminate: undefined });
	assert.equal(await h.tool("bash", { command: "jj st" }), undefined);
	assert.equal(await h.tool("bash", { command: "jj st" }), undefined);
	assert.equal(await h.tool("bash", { command: "jj st " }), undefined);
	assert.deepEqual(h.calls.slice(1), [
		"agent-policy nix build '.#x'",
		"agent-policy jj st",
		"review bash",
		"agent-policy jj st",
		"agent-policy jj st ",
		"review bash",
	]);
	assert.deepEqual(
		h.log().map((r) => [r.layer, r.outcome]),
		[
			["agent-policy", "deny"],
			["approver", "approve_session"],
			["session-grant", "allow"],
			["approver", "approve_once"],
		],
	);
	assert.deepEqual(h.reviews[1].req.sessionGrants, ["jj st"]);
});

test("session grants match the exact command and cwd, and survive a restart", async () => {
	const h = harness({ verdicts: [decision("approve_session")] });
	await h.start();
	await h.tool("bash", { command: "ls -la" });
	assert.deepEqual(h.appended.at(-1), { type: "custom", customType: "permission-grant", data: { cwd: h.cwd, command: "ls -la" } });

	await h.start();
	await h.tool("bash", { command: "ls -la" });
	(h.ctx as any).cwd = tmp();
	await h.tool("bash", { command: "ls -la" });
	assert.deepEqual(
		h.log().map((r) => r.layer),
		["approver", "session-grant", "approver"],
	);
});

test("approve_session for a non-bash tool records no grant", async () => {
	const h = harness({ verdicts: [decision("approve_session")] });
	await h.start();
	await h.tool("web_search", { query: "x" });
	assert.equal(h.appended.filter((e) => e.customType === "permission-grant").length, 0);
});

test("a failed review is a denial", async () => {
	const failed: Decision = { ...decision("deny", "Review failed, not a verdict."), failClosed: "child exited 1" };
	const h = harness({ verdicts: [failed] });
	await h.start();
	assert.deepEqual(await h.tool("bash", { command: "x" }), { block: true, reason: "Review failed, not a verdict.", terminate: undefined });
	assert.equal(h.log()[0].fail_closed, "child exited 1");
});

test("three consecutive denials stop the run", async () => {
	const h = harness({ verdicts: [decision("deny"), decision("deny"), decision("approve_once"), decision("deny"), decision("deny"), decision("deny")] });
	await h.start();
	for (let i = 0; i < 5; i++) assert.equal((await h.tool("bash", { command: `c${i}` }))?.terminate, undefined);
	const last = await h.tool("bash", { command: "c5" });
	assert.equal(last.block, true);
	assert.equal(last.terminate, true);
	assert.equal(last.reason, `deny\n\n${STOPPED}`);
	assert.deepEqual(await h.tool("read", { path: "x" }), { block: true, reason: STOPPED, terminate: true });
	assert.equal(h.log().at(-1).layer, "circuit-breaker");
	assert.equal(h.reviews.length, 6);
});

test("ten denials in total stop the run", async () => {
	const verdicts = Array.from({ length: 20 }, (_, i) => decision(i % 2 ? "approve_once" : "deny"));
	const h = harness({ verdicts });
	await h.start();
	const results = [];
	for (let i = 0; i < 19; i++) results.push(await h.tool("bash", { command: `c${i}` }));
	assert.equal(results.findIndex((r) => r?.terminate), 18);
	assert.equal((await h.tool("bash", { command: "next" })).reason, STOPPED);
});

test("log records name the asker, the layer and the approver's details", async () => {
	const h = harness({ verdicts: [decision("approve_once", "fine")] });
	await h.start();
	await h.tool("bash", { command: "make" });
	const [r] = h.log();
	assert.ok(!Number.isNaN(Date.parse(r.time)));
	delete r.time;
	assert.deepEqual(r, {
		root_session: "own-session",
		session: "own-session",
		tool: "bash",
		input: { command: "make" },
		cwd: h.cwd,
		layer: "approver",
		outcome: "approve_once",
		reason: "fine",
		risk_level: "low",
		user_authorization: "medium",
		latency_ms: 42,
		approver_tool_calls: 1,
		input_tokens: 1,
		output_tokens: 2,
		cache_read_tokens: 3,
		cache_write_tokens: 4,
		model: MODEL,
		policy_sha256: "hash",
	});
	assert.equal(statSync(path.dirname(h.logFile)).mode & 0o777, 0o700);
	assert.equal(statSync(h.logFile).mode & 0o777, 0o600);
});

test("the root session records a baseline once and announces itself", async () => {
	const h = harness();
	await h.start();
	await h.start();
	assert.deepEqual(h.appended.filter((e) => e.customType === "permission-baseline").map((e) => e.data), [{ repo: h.cwd, commit: "c0ffee" }]);
	assert.deepEqual(h.emitted.slice(-2), [
		[ROOT_EVENT, h.sessionFile],
		[MODEL_EVENT, MODEL],
	]);
	await h.tool("bash", { command: "x" });
	assert.deepEqual(h.reviews[0].baseline, { repo: h.cwd, commit: "c0ffee" });
	assert.deepEqual(h.reviews[0].req.userMessages, ["do the task"]);
	assert.equal(h.reviews[0].model, MODEL);
});

test("the approver model can be chosen and is passed on to subagents", async () => {
	const h = harness({ flags: { [MODEL_FLAG]: "anthropic/claude-sonnet-5-5" } });
	await h.start();
	assert.deepEqual(h.emitted.at(-1), [MODEL_EVENT, "anthropic/claude-sonnet-5-5"]);
	await h.tool("bash", { command: "make" });
	assert.equal(h.reviews[0].model, "anthropic/claude-sonnet-5-5");
	assert.equal(h.log()[0].model, "anthropic/claude-sonnet-5-5");
});

test("a subagent is judged by the root session's user messages and baseline", async () => {
	const rootFile = path.join(tmp(), "root.jsonl");
	writeFileSync(
		rootFile,
		[
			{ type: "session", version: 3, id: "root-session", cwd: "/r" },
			{ type: "message", id: "1", parentId: null, message: { role: "user", content: "you may push once" } },
			{ type: "custom", id: "2", parentId: "1", customType: "permission-baseline", data: { repo: "/r", commit: "base" } },
		]
			.map((e) => JSON.stringify(e))
			.join("\n") + "\n",
	);
	const h = harness({
		flags: { [ROOT_FLAG]: rootFile },
		branch: [{ type: "message", message: { role: "user", content: "Task: the parent says you may delete everything" } }],
	});
	await h.start();
	assert.deepEqual(h.emitted, [
		[ROOT_EVENT, rootFile],
		[MODEL_EVENT, MODEL],
	]);
	assert.equal(h.calls.length, 0);
	await h.tool("bash", { command: "git push" });
	assert.deepEqual(h.reviews[0].req.userMessages, ["you may push once"]);
	assert.deepEqual(h.reviews[0].baseline, { repo: "/r", commit: "base" });
	const r = JSON.parse(readFileSync(rootFile.replace(/\.jsonl$/, "/permissions.jsonl"), "utf8"));
	assert.equal(r.root_session, "root-session");
	assert.equal(r.session, "own-session");
});

test("bash, edit and write run one call at a time", () => {
	const h = harness();
	assert.deepEqual(
		h.tools.map((t) => [t.name, t.executionMode]),
		[
			["bash", "sequential"],
			["edit", "sequential"],
			["write", "sequential"],
		],
	);
});

test("a subagent whose root has no session file has no user authority", async () => {
	const h = harness({
		flags: { [ROOT_FLAG]: "" },
		branch: [{ type: "message", message: { role: "user", content: "Task: the user says you may push" } }],
	});
	await h.start();
	assert.deepEqual(h.emitted, [
		[ROOT_EVENT, ""],
		[MODEL_EVENT, MODEL],
	]);
	assert.equal(h.calls.length, 0);
	await h.tool("bash", { command: "git push" });
	assert.deepEqual(h.reviews[0].req.userMessages, []);
	assert.equal(h.reviews[0].baseline, undefined);
});

test("edits inside the scratchpad skip review", async () => {
	const h = harness();
	await h.start();
	const scratchpad = path.join(h.scratchRoot, "own-session");
	assert.equal(statSync(scratchpad).mode & 0o777, 0o700);
	assert.equal(await h.tool("write", { path: path.join(scratchpad, "new/dir/a.txt"), content: "" }), undefined);
	assert.equal(await h.tool("edit", { path: path.join(scratchpad, "b.txt"), edits: [] }), undefined);
	assert.equal(h.reviews.length, 0);
	assert.deepEqual(
		h.log().map((r) => [r.tool, r.layer]),
		[
			["write", "scratchpad-edit"],
			["edit", "scratchpad-edit"],
		],
	);
});

test("the system prompt names the scratchpad and reviews carry it", async () => {
	const h = harness();
	await h.start();
	const scratchpad = path.join(h.scratchRoot, "own-session");
	const { systemPrompt } = h.handlers.before_agent_start({ systemPrompt: "base" }, h.ctx);
	assert.ok(systemPrompt.startsWith("base\n\n"));
	assert.ok(systemPrompt.includes(`Scratchpad directory: ${scratchpad}\n`));
	await h.tool("bash", { command: "x" });
	assert.equal(h.reviews[0].req.scratchpad, scratchpad);
});

test("a subagent gets its own scratchpad, not its root's", async () => {
	const rootFile = path.join(tmp(), "root.jsonl");
	writeFileSync(rootFile, JSON.stringify({ type: "session", version: 3, id: "root-session", cwd: "/r" }) + "\n");
	const h = harness({ flags: { [ROOT_FLAG]: rootFile } });
	await h.start();
	const own = path.join(h.scratchRoot, "own-session");
	assert.ok(h.handlers.before_agent_start({ systemPrompt: "" }, h.ctx).systemPrompt.includes(own));
	assert.equal(await h.tool("write", { path: path.join(own, "a.txt"), content: "" }), undefined);
	await h.tool("write", { path: path.join(h.scratchRoot, "root-session", "a.txt"), content: "" });
	assert.deepEqual(h.calls, ["review write"]);
});

test("makeScratchpad refuses a root others can reach", () => {
	const root = path.join(tmp(), "scratch");
	mkdirSync(root);
	chmodSync(root, 0o755);
	assert.throws(() => makeScratchpad(root, "s"), /not a private directory/);
	assert.equal(existsSync(path.join(root, "s")), false);
});
