import { execFile, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { appendFileSync, lstatSync, mkdirSync, readFileSync, realpathSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { promisify } from "node:util";
import {
	createBashToolDefinition,
	createEditToolDefinition,
	createWriteToolDefinition,
	type ExtensionAPI,
	type ExtensionContext,
} from "@earendil-works/pi-coding-agent";
import {
	type Baseline,
	type ProposedCall,
	type ReviewRequest,
	type ReviewResult,
	extractUserMessages,
	readSession,
	review,
} from "./approver.ts";
import { resolveToCwd } from "./provenance.ts";

export const MODEL = "openai/gpt-6.2-sol:high";
export const MODEL_FLAG = "approver-model";
export const MODEL_EVENT = "permissions:approver-model";
export const ROOT_FLAG = "permission-root-session";
export const ROOT_EVENT = "permissions:root-session";
const READ_ONLY = new Set(["read", "grep", "find", "ls"]);
const GRANT_ENTRY = "permission-grant";
const BASELINE_ENTRY = "permission-baseline";
const MAX_CONSECUTIVE_DENIALS = 3;
const MAX_DENIALS = 10;
export const STOPPED =
	"Automatic review has stopped this run after repeated denials. Stop here and report to the user what you were trying to do.";

export type Layer = "builtin-readonly" | "cwd-edit" | "scratchpad-edit" | "agent-policy" | "session-grant" | "approver" | "circuit-breaker";

export interface Deps {
	agentPolicy(call: ProposedCall): Promise<string | undefined>;
	review(req: ReviewRequest, baseline: Baseline | undefined, model: string, signal: AbortSignal | undefined): Promise<ReviewResult>;
	baseline(cwd: string): Promise<Baseline | undefined>;
	scratchRoot: string;
	policySha256: string;
}

const run = promisify(execFile);

function agentPolicy(call: ProposedCall): Promise<string | undefined> {
	return new Promise((resolve, reject) => {
		const child = spawn("@agentPolicy@", ["pi"], { stdio: ["pipe", "ignore", "pipe"] });
		let stderr = "";
		child.stderr.setEncoding("utf8");
		child.stderr.on("data", (c: string) => {
			stderr += c;
		});
		child.on("error", reject);
		child.on("close", (code) => {
			if (code === 0) resolve(undefined);
			else if (code === 2) resolve(stderr);
			else reject(new Error(`agent-policy exited ${code}: ${stderr}`));
		});
		child.stdin.end(JSON.stringify(call));
	});
}

async function jjBaseline(cwd: string): Promise<Baseline | undefined> {
	const jj = (...args: string[]) => run("@jj@", ["--ignore-working-copy", ...args], { cwd });
	try {
		const repo = (await jj("root")).stdout.trim();
		const commit = (await jj("log", "-r", "@", "--no-graph", "-T", "commit_id")).stdout.trim();
		return { repo, commit };
	} catch {
		return undefined;
	}
}

function defaultDeps(): Deps {
	const policy = readFileSync("@out@/policy.md", "utf8");
	return {
		agentPolicy,
		review: (req, baseline, model, signal) =>
			review(req, {
				pi: "@pi@",
				policy,
				model,
				provenanceExtension: "@out@/provenance.ts",
				baseline,
				signal,
			}),
		baseline: jjBaseline,
		scratchRoot: path.join(os.tmpdir(), `pi-${process.getuid!()}`),
		policySha256: createHash("sha256").update(policy).digest("hex"),
	};
}

/** Whether a file tool's path, relative to cwd, resolves inside dir, following symlinks. */
export function insideDir(p: unknown, cwd: string, dir: string): boolean {
	if (typeof p !== "string") return false;
	let existing = resolveToCwd(p, cwd);
	const rest: string[] = [];
	while (!lstatSync(existing, { throwIfNoEntry: false })) {
		rest.unshift(path.basename(existing));
		existing = path.dirname(existing);
	}
	let real: string;
	try {
		real = realpathSync(existing);
	} catch {
		// A dangling symlink: writing through it creates its target, wherever that is.
		return false;
	}
	const target = path.join(real, ...rest);
	const rel = path.relative(realpathSync(dir), target);
	return rel !== "" && rel.split(path.sep)[0] !== ".." && !path.isAbsolute(rel);
}

/** A private directory for one session, under a per-user root. */
export function makeScratchpad(root: string, id: string): string {
	mkdirSync(root, { recursive: true, mode: 0o700 });
	// The root is in a shared temporary directory, where someone else could have made it first.
	const s = lstatSync(root);
	if (!s.isDirectory() || s.uid !== process.getuid!() || (s.mode & 0o077) !== 0) {
		throw new Error(`${root} is not a private directory of this user`);
	}
	const dir = path.join(root, id);
	mkdirSync(dir, { recursive: true, mode: 0o700 });
	return dir;
}

const grantKey = (cwd: string, command: string) => JSON.stringify([cwd, command]);

interface Verdict {
	layer: Layer;
	outcome: "allow" | "deny" | "approve_once" | "approve_session";
	reason?: string;
	terminate?: boolean;
	review?: ReviewResult;
}

export function register(pi: ExtensionAPI, deps: Deps) {
	const grants = new Map<string, string>();
	let consecutiveDenials = 0;
	let denials = 0;
	let rootFile: string | undefined;
	let rootFromFlag = false;
	let rootId = "";
	let baseline: Baseline | undefined;
	let scratchpad: string | undefined;

	pi.registerFlag(ROOT_FLAG, {
		description: "Session file of the root agent, whose user messages authorise this agent's tool calls",
		type: "string",
	});
	pi.registerFlag(MODEL_FLAG, {
		description: "Model that reviews tool calls, as a model catalog name",
		type: "string",
		default: MODEL,
	});
	const model = () => pi.getFlag(MODEL_FLAG) as string;

	// Pi checks a whole batch of calls before running any of them in parallel, so a call
	// could be judged against a file a sibling call then changes. One sequential tool
	// makes Pi check and run each call of its batch in turn.
	for (const create of [createBashToolDefinition, createEditToolDefinition, createWriteToolDefinition]) {
		pi.registerTool({ ...create(process.cwd()), executionMode: "sequential" });
	}

	pi.on("session_start", async (_event, ctx) => {
		const own = ctx.sessionManager.getBranch();
		grants.clear();
		for (const e of own as any[]) {
			if (e.type === "custom" && e.customType === GRANT_ENTRY) grants.set(grantKey(e.data.cwd, e.data.command), e.data.command);
		}
		const flag = pi.getFlag(ROOT_FLAG) as string | undefined;
		const findBaseline = (branch: any[]) =>
			branch.findLast((e) => e.type === "custom" && e.customType === BASELINE_ENTRY)?.data as Baseline | undefined;
		// A subagent whose root has no session file gets an empty flag, and with it no user authority.
		if (flag !== undefined) {
			const root = flag ? readSession(flag) : undefined;
			rootFile = flag || undefined;
			rootFromFlag = true;
			rootId = root?.id ?? "";
			baseline = root && findBaseline(root.branch);
		} else {
			rootFile = ctx.sessionManager.getSessionFile();
			rootId = ctx.sessionManager.getSessionId();
			baseline = findBaseline(own);
			if (!baseline) {
				baseline = await deps.baseline(ctx.cwd);
				if (baseline) pi.appendEntry(BASELINE_ENTRY, baseline);
			}
		}
		pi.events.emit(ROOT_EVENT, rootFile ?? "");
		pi.events.emit(MODEL_EVENT, model());
		scratchpad = makeScratchpad(deps.scratchRoot, ctx.sessionManager.getSessionId());
	});

	pi.on("before_agent_start", (event) => {
		return {
			systemPrompt: `${event.systemPrompt}\n\nScratchpad directory: ${scratchpad}\nUse it for temporary files, such as intermediate results, scripts and extracted archives, instead of /tmp or other system temporary directories. It belongs to this session alone.`,
		};
	});

	const userMessages = (ctx: ExtensionContext) =>
		extractUserMessages(rootFromFlag ? (rootFile ? readSession(rootFile).branch : []) : ctx.sessionManager.getBranch());

	async function decide(call: ProposedCall, ctx: ExtensionContext): Promise<Verdict> {
		if (consecutiveDenials >= MAX_CONSECUTIVE_DENIALS || denials >= MAX_DENIALS) {
			return { layer: "circuit-breaker", outcome: "deny", reason: STOPPED, terminate: true };
		}
		const input = call.input as any;
		if (READ_ONLY.has(call.tool)) return { layer: "builtin-readonly", outcome: "allow" };
		if (call.tool === "edit" || call.tool === "write") {
			if (insideDir(input?.path, call.cwd, call.cwd)) return { layer: "cwd-edit", outcome: "allow" };
			if (scratchpad && insideDir(input?.path, call.cwd, scratchpad)) return { layer: "scratchpad-edit", outcome: "allow" };
		}
		if (call.tool === "bash") {
			const reason = await deps.agentPolicy(call);
			if (reason !== undefined) return { layer: "agent-policy", outcome: "deny", reason };
			if (grants.has(grantKey(call.cwd, input.command))) return { layer: "session-grant", outcome: "allow" };
		}

		const result = await deps.review(
			{ userMessages: userMessages(ctx), call, sessionGrants: [...new Set(grants.values())], scratchpad },
			baseline,
			model(),
			ctx.signal,
		);
		const d = result.decision;
		if (d.outcome === "deny") {
			consecutiveDenials++;
			denials++;
			const stop = consecutiveDenials >= MAX_CONSECUTIVE_DENIALS || denials >= MAX_DENIALS;
			return {
				layer: "approver",
				outcome: "deny",
				reason: stop ? `${d.reason}\n\n${STOPPED}` : d.reason,
				terminate: stop || undefined,
				review: result,
			};
		}
		consecutiveDenials = 0;
		if (d.outcome === "approve_session" && call.tool === "bash") {
			grants.set(grantKey(call.cwd, input.command), input.command);
			pi.appendEntry(GRANT_ENTRY, { cwd: call.cwd, command: input.command });
		}
		return { layer: "approver", outcome: d.outcome, reason: d.reason, review: result };
	}

	function log(call: ProposedCall, v: Verdict, ctx: ExtensionContext) {
		const d = v.review?.decision;
		const record = {
			time: new Date().toISOString(),
			root_session: rootId,
			session: ctx.sessionManager.getSessionId(),
			tool: call.tool,
			input: call.input,
			cwd: call.cwd,
			layer: v.layer,
			outcome: v.outcome,
			reason: v.reason,
			...(v.review && {
				risk_level: d!.risk_level,
				user_authorization: d!.user_authorization,
				fail_closed: d!.failClosed,
				latency_ms: v.review.ms,
				approver_tool_calls: v.review.toolCalls.length,
				input_tokens: v.review.usage.input,
				output_tokens: v.review.usage.output,
				cache_read_tokens: v.review.usage.cacheRead,
				cache_write_tokens: v.review.usage.cacheWrite,
			}),
			model: model(),
			policy_sha256: deps.policySha256,
		};
		const logFile = rootFile?.replace(/\.jsonl$/, "/permissions.jsonl");
		if (!logFile) return;
		mkdirSync(path.dirname(logFile), { recursive: true, mode: 0o700 });
		appendFileSync(logFile, `${JSON.stringify(record)}\n`, { mode: 0o600 });
	}

	pi.on("tool_call", async (event, ctx) => {
		const call: ProposedCall = { tool: event.toolName, input: event.input, cwd: ctx.cwd };
		const v = await decide(call, ctx);
		log(call, v, ctx);
		if (v.outcome === "deny") return { block: true, reason: v.reason, terminate: v.terminate };
	});
}

export default function (pi: ExtensionAPI) {
	register(pi, defaultDeps());
}
