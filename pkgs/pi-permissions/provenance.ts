import { execFile } from "node:child_process";
import { readFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { promisify } from "node:util";
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import { Type } from "typebox";

const run = promisify(execFile);

export type Provenance =
	| "unchanged since session start"
	| "modified since session start"
	| "untracked"
	| "no version control";

/** Resolve a tool path the way Pi's file tools do: `@` prefix, `~` and the cwd. */
export function resolveToolPath(p: string, cwd: string): string {
	const s = p.startsWith("@") ? p.slice(1) : p;
	const home = s === "~" || s.startsWith("~/") ? os.homedir() + s.slice(1) : s;
	return path.resolve(cwd, home);
}

async function onDisk(file: string): Promise<Buffer | undefined> {
	try {
		return await readFile(file);
	} catch (e: any) {
		if (e.code === "ENOENT") return undefined;
		throw e;
	}
}

/**
 * Compare a file with its content at the baseline commit. Every jj command takes
 * --ignore-working-copy, so nothing is snapshotted and no operation is written.
 */
export async function provenance(
	file: string,
	baseline: { repo: string; commit: string } | undefined,
	jj: string,
): Promise<Provenance> {
	if (!baseline) return "no version control";
	const rel = path.relative(baseline.repo, file);
	if (rel === "" || rel === ".." || rel.startsWith(`..${path.sep}`) || path.isAbsolute(rel)) {
		return "no version control";
	}
	const fileset = `root-file:${JSON.stringify(rel)}`;
	const jjOpts = { cwd: baseline.repo, encoding: "buffer" as const, maxBuffer: 1 << 30 };
	const disk = await onDisk(file);
	let atBaseline: Buffer;
	try {
		atBaseline = (await run(jj, ["--ignore-working-copy", "file", "show", "-r", baseline.commit, fileset], jjOpts)).stdout;
	} catch (e) {
		const listed = await run(jj, ["--ignore-working-copy", "file", "list", "-r", baseline.commit, fileset], jjOpts);
		if (listed.stdout.length === 0) return "untracked";
		throw e;
	}
	return disk !== undefined && disk.equals(atBaseline) ? "unchanged since session start" : "modified since session start";
}

export default function (pi: ExtensionAPI) {
	pi.registerFlag("provenance-repo", { description: "Root of the jj repository the baseline belongs to", type: "string" });
	pi.registerFlag("provenance-baseline", { description: "jj commit the agent's session started from", type: "string" });

	pi.registerTool({
		name: "provenance",
		label: "Provenance",
		description:
			"Whether a file is unchanged since the agent's session started, modified since then, untracked (absent at session start), or under no version control.",
		parameters: Type.Object({ path: Type.String({ description: "File path, relative to the working directory or absolute" }) }),
		async execute(_id, params, _signal, _onUpdate, ctx) {
			const repo = pi.getFlag("provenance-repo") as string | undefined;
			const commit = pi.getFlag("provenance-baseline") as string | undefined;
			const file = resolveToolPath(params.path, ctx.cwd);
			const answer = await provenance(file, repo && commit ? { repo, commit } : undefined, "@jj@");
			return { content: [{ type: "text", text: answer }], details: undefined };
		},
	});
}
