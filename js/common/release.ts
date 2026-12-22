import { execSync } from "node:child_process";
import { published } from "./published.ts";

// Read package.json to get name and version
const pkg = JSON.parse(await Bun.file("package.json").text());
const { name, version } = pkg;

if (published(name, version)) {
	console.log(`⏭️  ${name}@${version} already published, skipping`);
	process.exit(0);
}

console.log(`📦 Building ${name}@${version}...`);
execSync("bun run build", { stdio: "inherit" });

console.log(`🚀 Publishing ${name}@${version}...`);
execSync("npm publish --access public", {
	stdio: "inherit",
	cwd: "dist",
});
