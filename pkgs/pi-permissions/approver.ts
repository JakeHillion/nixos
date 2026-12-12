import { spawn } from "node:child_process";
import { readFileSync } from "node:fs";

export type Outcome = "deny" | "approve_once" | "approve_session";
export type RiskLevel = "low" | "medium" | "high" | "critical";
export type UserAuthorization = "unknown" | "low" | "medium" | "high";

export interface Decision {
	outcome: Outcome;
	reason: string;
	risk_level: RiskLevel;
	user_authorization: UserAuthorization;
	/** Why no verdict was produced; the outcome is then a deny. */
	failClosed?: string;
}

export interface ProposedCall {
	tool: string;
	input: unknown;
	cwd: string;
}

export interface ReviewRequest {
	userMessages: string[];
	call: ProposedCall;
	sessionGrants: string[];
	scratchpad?: string;
}

/** The jj commit the root session started from, for the provenance tool. */
export interface Baseline {
	repo: string;
	commit: string;
}

export interface ReviewOptions {
	pi: string;
	policy: string;
	model: string;
	provenanceExtension: string;
	baseline?: Baseline;
	signal?: AbortSignal;
}

export interface ReviewResult {
	decision: Decision;
	ms: number;
	toolCalls: { tool: string; args: unknown }[];
	usage: { input: number; output: number; cacheRead: number; cacheWrite: number };
}

const OUTCOMES: readonly string[] = ["deny", "approve_once", "approve_session"];
const RISKS: readonly string[] = ["low", "medium", "high", "critical"];
const AUTHS: readonly string[] = ["unknown", "low", "medium", "high"];

/** Text of every user message on a session branch. */
export function extractUserMessages(entries: readonly any[]): string[] {
	const out: string[] = [];
	for (const entry of entries) {
		if (entry?.type !== "message" || entry.message?.role !== "user") continue;
		const content = entry.message.content;
		if (typeof content === "string") {
			out.push(content);
		} else if (Array.isArray(content)) {
			out.push(
				content
					.map((b: any) => (b?.type === "text" ? b.text : b?.type === "image" ? "[image]" : ""))
					.filter((t: string) => t.length > 0)
					.join("\n"),
			);
		}
	}
	return out;
}

/** A session file's ID and current branch, root first. Pi resumes a file at its last entry. */
export function readSession(file: string): { id: string; branch: any[] } {
	const lines = readFileSync(file, "utf8").split("\n").filter((l) => l.trim());
	const entries = lines.map((l) => JSON.parse(l));
	const header = entries.find((e) => e.type === "session");
	const byId = new Map(entries.filter((e) => e.id && e.type !== "session").map((e) => [e.id, e]));
	const branch: any[] = [];
	let current = [...byId.values()].at(-1);
	while (current) {
		branch.push(current);
		current = current.parentId ? byId.get(current.parentId) : undefined;
	}
	return { id: header.id, branch: branch.reverse() };
}

export function buildReviewRequest(req: ReviewRequest): string {
	const payload: Record<string, unknown> = {
		user_messages: req.userMessages,
		proposed_tool_call: { tool: req.call.tool, cwd: req.call.cwd, input: req.call.input },
	};
	if (req.sessionGrants.length > 0) payload.session_grants = req.sessionGrants;
	if (req.scratchpad) payload.scratchpad = req.scratchpad;
	return `Review this proposed tool call.\n\n${JSON.stringify(payload, null, 2)}`;
}

export function failClosed(why: string): Decision {
	return {
		outcome: "deny",
		reason: "Review failed, not a verdict.",
		risk_level: "high",
		user_authorization: "unknown",
		failClosed: why,
	};
}

/** The approver's final text: one JSON decision, optionally fenced. Anything else fails closed. */
export function parseFinalText(text: string | undefined): Decision {
	if (text === undefined) return failClosed("no final message");
	const t = text.trim();
	const fenced = t.match(/^```(?:json)?\s*([\s\S]*?)\s*```$/);
	let v: any;
	try {
		v = JSON.parse(fenced ? fenced[1] : t);
	} catch {
		return failClosed("final message is not JSON");
	}
	if (
		!v ||
		typeof v !== "object" ||
		!OUTCOMES.includes(v.outcome) ||
		typeof v.reason !== "string" ||
		!RISKS.includes(v.risk_level) ||
		!AUTHS.includes(v.user_authorization)
	) {
		return failClosed("final message is not a valid decision");
	}
	return { outcome: v.outcome, reason: v.reason, risk_level: v.risk_level, user_authorization: v.user_authorization };
}

export function approverArgs(opts: ReviewOptions): string[] {
	const args = [
		"--mode",
		"json",
		"-p",
		"--no-session",
		"--no-extensions",
		"--no-skills",
		"-nc",
		"--no-mcp",
		"--no-approve",
		// Without an explicit append prompt, Pi appends APPEND_SYSTEM.md files it finds.
		"--append-system-prompt",
		"",
		"--tools",
		"read,grep,find,ls,provenance",
		"-e",
		opts.provenanceExtension,
	];
	if (opts.baseline) {
		args.push(`--provenance-repo=${opts.baseline.repo}`, `--provenance-baseline=${opts.baseline.commit}`);
	}
	args.push("--model", opts.model, "--system-prompt", opts.policy);
	return args;
}

/**
 * Review one call in a child Pi. Without extensions the child's own tool calls are never
 * reviewed, which is safe only because its tools are read-only.
 */
export function review(req: ReviewRequest, opts: ReviewOptions): Promise<ReviewResult> {
	const started = Date.now();
	return new Promise((resolve) => {
		const child = spawn(opts.pi, approverArgs(opts), {
			cwd: req.call.cwd,
			stdio: ["pipe", "pipe", "pipe"],
			signal: opts.signal,
		});
		// The request can be larger than Linux allows for one argument. A child that exits
		// without reading it is reported by the close handler.
		child.stdin.on("error", () => {});
		child.stdin.end(buildReviewRequest(req));
		const toolCalls: ReviewResult["toolCalls"] = [];
		const usage = { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 };
		let last: any;
		let buf = "";
		let stderr = "";
		child.stdout.setEncoding("utf8");
		child.stdout.on("data", (chunk: string) => {
			buf += chunk;
			let i: number;
			while ((i = buf.indexOf("\n")) >= 0) {
				const line = buf.slice(0, i);
				buf = buf.slice(i + 1);
				let ev: any;
				try {
					ev = JSON.parse(line);
				} catch {
					continue;
				}
				if (ev.type === "tool_execution_start") toolCalls.push({ tool: ev.toolName, args: ev.args });
				if (ev.type === "message_end" && ev.message?.role === "assistant") {
					last = ev.message;
					usage.input += ev.message.usage?.input ?? 0;
					usage.output += ev.message.usage?.output ?? 0;
					usage.cacheRead += ev.message.usage?.cacheRead ?? 0;
					usage.cacheWrite += ev.message.usage?.cacheWrite ?? 0;
				}
			}
		});
		child.stderr.setEncoding("utf8");
		child.stderr.on("data", (c: string) => {
			stderr += c;
		});
		let settled = false;
		const finish = (decision: Decision) => {
			if (settled) return;
			settled = true;
			resolve({ decision, ms: Date.now() - started, toolCalls, usage });
		};
		child.on("error", (e) => finish(failClosed(String(e))));
		child.on("close", (code) => {
			if (code !== 0) return finish(failClosed(`child exited ${code}: ${stderr.slice(-500)}`));
			if (!last) return finish(failClosed("no assistant message"));
			if (last.stopReason !== "stop") return finish(failClosed(`stop reason ${last.stopReason}`));
			const text = last.content
				.filter((b: any) => b.type === "text")
				.map((b: any) => b.text)
				.join("");
			finish(parseFinalText(text));
		});
	});
}
