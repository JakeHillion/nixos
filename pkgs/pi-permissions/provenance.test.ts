import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import registerProvenance, { provenance, resolveToolPath } from "./provenance.ts";

const jj = (repo: string, ...args: string[]) => execFileSync("jj", args, { cwd: repo, encoding: "utf8" });
const opIds = (repo: string) => jj(repo, "--ignore-working-copy", "op", "log", "--no-graph", "-T", 'id ++ "\\n"');
const wcCommit = (repo: string) => jj(repo, "--ignore-working-copy", "log", "-r", "@", "--no-graph", "-T", "commit_id");

function repoWithBaseline() {
	const repo = mkdtempSync(path.join(os.tmpdir(), "provenance-"));
	jj(repo, "git", "init");
	mkdirSync(path.join(repo, "scripts"));
	writeFileSync(path.join(repo, "scripts/run.sh"), "echo repo\n");
	writeFileSync(path.join(repo, "edited.sh"), "echo before\n");
	writeFileSync(path.join(repo, 'odd "name".sh'), "echo odd\n");
	writeFileSync(path.join(repo, "deleted.sh"), "echo gone\n");
	jj(repo, "status");
	return { repo, commit: wcCommit(repo) };
}

test("classifies files against the baseline without touching the repo", async () => {
	const baseline = repoWithBaseline();
	const { repo } = baseline;
	writeFileSync(path.join(repo, "edited.sh"), "echo after\n");
	writeFileSync(path.join(repo, "new.sh"), "echo new\n");
	rmSync(path.join(repo, "deleted.sh"));
	const ops = opIds(repo);

	const p = (f: string) => provenance(path.join(repo, f), baseline, "jj");
	assert.equal(await p("scripts/run.sh"), "unchanged since session start");
	assert.equal(await p('odd "name".sh'), "unchanged since session start");
	assert.equal(await p("edited.sh"), "modified since session start");
	assert.equal(await p("deleted.sh"), "modified since session start");
	assert.equal(await p("new.sh"), "untracked");
	assert.equal(await provenance(path.join(os.tmpdir(), "elsewhere.sh"), baseline, "jj"), "no version control");
	assert.equal(await provenance(path.join(repo, "edited.sh"), undefined, "jj"), "no version control");

	assert.equal(opIds(repo), ops);
	assert.equal(wcCommit(repo), baseline.commit);
});

test("the tool resolves paths from the cwd and reads its flags", async () => {
	const baseline = repoWithBaseline();
	writeFileSync(path.join(baseline.repo, "scripts/run.sh"), "echo changed\n");
	let tool: any;
	const flags: Record<string, string> = { "provenance-repo": baseline.repo, "provenance-baseline": baseline.commit };
	const registered: string[] = [];
	registerProvenance({
		registerFlag: (name: string) => registered.push(name),
		getFlag: (name: string) => flags[name],
		registerTool: (t: any) => {
			tool = t;
		},
	} as any);
	assert.deepEqual(registered.sort(), ["provenance-baseline", "provenance-repo"]);
	assert.equal(tool.name, "provenance");
	const r = await tool.execute("id", { path: "run.sh" }, undefined, undefined, { cwd: path.join(baseline.repo, "scripts") });
	assert.equal(r.content[0].text, "modified since session start");

	assert.equal(resolveToolPath("@~/x", "/cwd"), path.join(os.homedir(), "x"));
	assert.equal(resolveToolPath("a/b", "/cwd"), "/cwd/a/b");
	assert.equal(resolveToolPath("/abs", "/cwd"), "/abs");
});
