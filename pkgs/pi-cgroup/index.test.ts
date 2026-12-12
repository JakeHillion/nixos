import assert from "node:assert/strict";
import { test } from "node:test";
import { LAUNCH, spawnInto, toolsCgroup } from "./index.ts";

const scope = "/user.slice/user-1000.slice/user@1000.service/app.slice/run-p1.scope";
const existing = (...dirs: string[]) => (p: string) => dirs.map((d) => `/sys/fs/cgroup${scope}/${d}`).includes(p);

test("commands of an agent in an agent scope's main go to the scope's tools", () => {
	assert.equal(toolsCgroup(`0::${scope}/main\n`, existing("main", "supervisor")), `/sys/fs/cgroup${scope}/tools`);
});

test("outside main, or in a main with no supervisor beside it, there is no tools cgroup", () => {
	assert.equal(toolsCgroup(`0::${scope}/claude-code-bash\n`, existing("main", "supervisor")), undefined);
	assert.equal(toolsCgroup(`0::${scope}/tools\n`, existing("main", "supervisor")), undefined);
	assert.equal(toolsCgroup(`0::${scope}/main\n`, existing("main")), undefined);
	assert.equal(toolsCgroup("0::/user.slice/user-1000.slice/session-1.scope\n", () => true), undefined);
	assert.equal(toolsCgroup("0::/\n", () => true), undefined);
});

test("the launcher runs the shell in the cgroup", () => {
	const s = spawnInto("/sys/fs/cgroup/x/tools", { program: "/bin/bash", args: ["-c"], cwd: "/", env: {} });
	assert.deepEqual(s, { program: LAUNCH, args: ["/sys/fs/cgroup/x/tools", "/bin/bash", "-c"], cwd: "/", env: {} });
});
