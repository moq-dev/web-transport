// Follow the package entry points so re-exports and default exports are checked at their definitions.
import { relative } from "node:path";
import * as ts from "typescript/ast";
import { API, SymbolFlags } from "typescript/async";
import { workspaces } from "../../package.json";

const entries = workspaces.map((dir) => `${dir}/src/index.ts`);
await using api = new API();
await using program = await api.createProgram(entries, { types: [] });
const { checker } = program.getProject();
const seen = new Set<ts.Node>();

function check(node: ts.Declaration) {
	if (seen.has(node)) return;
	seen.add(node);
	const name = ts.getNameOfDeclaration(node);
	if (name && ts.isPrivateIdentifier(name)) return;
	if (ts.getCombinedModifierFlags(node) & (ts.ModifierFlags.Private | ts.ModifierFlags.Protected)) return;
	if (ts.isClassStaticBlockDeclaration(node)) return;

	if (!ts.getJSDocCommentsAndTags(node).some((doc) => ts.getTextOfJSDocComment(doc.comment)?.trim())) {
		const file = node.getSourceFile();
		const { line } = file.getLineAndCharacterOfPosition(node.getStart());
		console.error(
			`${relative(".", file.fileName)}:${line + 1}: missing TSDoc for ${name?.getText() ?? ts.SyntaxKind[node.kind]}`,
		);
		process.exitCode = 1;
	}
	if (ts.isClassLikeDeclaration(node) || ts.isInterfaceDeclaration(node) || ts.isEnumDeclaration(node)) {
		for (const member of node.members) check(member);
	}
	if (ts.isTypeAliasDeclaration(node) && ts.isTypeLiteralNode(node.type)) {
		for (const member of node.type.members) check(member);
	}
	if (ts.isConstructorDeclaration(node)) {
		for (const param of node.parameters) if (ts.isParameterPropertyDeclaration(param, node)) check(param);
	}
}

for (const entry of entries) {
	const source = await program.getSourceFile(entry);
	if (!source) throw new Error(`Missing entry point ${entry}`);
	const module = await api.getSymbol(source);
	if (!module) throw new Error(`Expected a module at ${entry}`);
	for (const symbol of await checker.getExportsOfModule(module)) {
		const target = symbol.flags & SymbolFlags.Alias ? await checker.getAliasedSymbol(symbol) : symbol;
		if (!target.declarations.length) throw new Error(`Unresolved export ${symbol.name} in ${entry}`);
		for (const handle of target.declarations) {
			const declaration = await handle.resolve();
			if (!declaration) throw new Error(`Unresolved declaration for ${symbol.name} in ${entry}`);
			check(declaration);
		}
	}
}
