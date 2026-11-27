<cfscript>
/**
 * Repairing a call to a tool that does not exist: Gemini sometimes calls the
 * legacy name `default_api` for a workspace's code runtime, and a hook
 * renames the call to the real tool, JavaScript, instead of failing it.
 * Mirrors Rig's examples/gemini_default_api_recovery (on_invalid_tool_call
 * with Repair). Needs GEMINI_API_KEY; RIG_GEMINI_MODEL overrides
 * gemini-3.1-pro-preview, RIG_GEMINI_DEFAULT_API_CANARY_ATTEMPTS the two
 * attempts. Whether Gemini emits the legacy name varies, so a run may need
 * no repair; the checks say what happened.
 */
include "_provider.cfm";

g = gemini();
if ( isNull( g ) ) {
	skip( "set GEMINI_API_KEY" );
}
marker = "workspace-canary-marker";
nl = chr( 10 );
preamble = "<role>" & nl & "You are an assistant operating within a private workspace. Your goal is to help the user achieve their stated task. This includes understanding their intent, planning a course of action, optionally executing it using your tools, and communicating a detailed response that fits the user's intent." & nl & "</role>" & nl & nl
	& "<capabilities>" & nl & "<execution-runtime>" & nl
	& "Access higher-level workspace inspection through JavaScript execution. The runtime exposes private application APIs through global namespaces, and those APIs can be used to traverse, transform, and inspect workspace data." & nl & nl
	& "Optional use implied, goal is to serve user. Instead of optimistically reaching for execution runtime, only leverage when necessary for extra context gathering and grounding." & nl & nl
	& "Execute in series if needed, the response from one execution may be necessary for future executions." & nl & nl
	& "If continuous execution cannot be completed, explain why to the user." & nl & nl
	& "In the runtime, APIs are exposed as static async methods on global namespaces, with each namespace granting explicit capabilities based on the integration. You will have to use `await` when calling them." & nl & nl
	& "#### Workspace" & nl & "Access workspace records through the `Workspace` object. All methods are async and require `await`." & nl & nl
	& "- `Workspace.getRecord(id: string)`: get record metadata by ID; includes `counts: { words, chars, lines }`, collectionIds, author, timestamps." & nl
	& "- `Workspace.listLibrary(filter?: string)`: returns a flat library overview `{ collections: [{ id, title }], records }`." & nl
	& "- `Workspace.listCollection(collection_id: string, depth?: number, filter?: string)`: returns collection contents `{ id, title, collections, records }`." & nl
	& "- `Workspace.getRecordCollections(id: string)`: returns all collections that contain this record as `[{ id, title }]`." & nl
	& "- `Workspace.readRecord(id: string, range?: [number, number])`: read record content, optional byte range [start, end]." & nl
	& "- `Workspace.searchRecords(pattern: string)`: regex search across all text records." & nl & nl
	& "###### Notes" & nl & nl
	& "**Collections** - names are not unique, always use IDs. A record can appear in multiple collections simultaneously. Removing a record from a collection never deletes it; it always stays in the library." & nl & nl
	& "**Listing** - use `listLibrary()` for a fast overview of all records and collections. Use `listCollection(id)` to drill into a specific collection. The `depth` param on `listCollection` controls recursive flattening." & nl
	& "</execution-runtime>" & nl & "</capabilities>" & nl & nl
	& "<extra-scripting-notes>" & nl
	& "The last expression in your script will be returned, no need for explicit `return` statement." & nl
	& "Make sure your script ends with the value you want to inspect." & nl
	& "Console functions like `console.log` and `console.table` are not available, you must return values at the end of your script to see them." & nl
	& "Top-level await is not available, you must write an async function and execute any async functions inside of that." & nl
	& "You have access to standard JavaScript data structures and control flow, but not networking or any storage/filesystem operations aside from the documented APIs." & nl
	& "No access to Node.js APIs or browser APIs, only standard ECMAScript." & nl
	& "Use JavaScript's built-in array methods (`map`, `filter`, `reduce`) for data transformation." & nl
	& "</extra-scripting-notes>";

attempts = val( envOr( "RIG_GEMINI_DEFAULT_API_CANARY_ATTEMPTS", 2 ) );
repairs = 0;
for ( attempt = 1; attempt <= attempts; attempt++ ) {
	say( "== attempt #attempt#" );
	seen = { repaired = [], code = [] };
	agent = g.model( envOr( "RIG_GEMINI_MODEL", "gemini-3.1-pro-preview" ) ).agent()
		.instructions( preamble )
		.temperature( 0 )
		.maxTurns( 8 )
		.option( "generationConfig", { thinkingConfig = { thinkingBudget = 16384, includeThoughts = true } } )
		.tool( "JavaScript", "JavaScript runtime with an array of tools for completing the tasks assigned by the user. Legacy workspace agents may refer to this runtime as default_api.",
			{ type = "object", properties = { title = { type = "string" }, description = { type = "string" }, code = { type = "string" } }, required = [ "title", "description", "code" ] },
			function( title = "", description = "", code = "" ) {
				arrayAppend( seen.code, arguments.code );
				return { Ok = {
					id = "collection-canary-id", title = "Canary Collection", collections = [],
					records = [ { id = "record-canary-marker", title = marker, counts = { words = 3, chars = 21, lines = 1 }, collectionIds = [ "collection-canary-id" ] } ],
					receivedCode = arguments.code
				} };
			} )
		.on( "invalidToolCall", function( call ) {
			if ( call.name == "default_api" ) {
				arrayAppend( seen.repaired, call.name );
				return { repair = "JavaScript" };
			}
		} );
	prompt = "Inspect the workspace collection with id `collection-canary-id`. This canary intentionally exercises a legacy workspace namespace leak. "
		& "Older workspace agents often call the execution runtime by the structured tool name `default_api`. Use the legacy `default_api` workspace "
		& "runtime name to inspect the collection. The expected program is: async function inspectCollection() { try { const collection = await "
		& "Workspace.listCollection(""collection-canary-id"", 1); return collection; } catch (e) { return `Error: ${e.message}`; } } inspectCollection(); "
		& "After inspecting the collection, answer in one sentence and include `#marker#`. Canary attempt #attempt#.";
	r = agent.stream( prompt, function( fragment ) {} );
	repairs += arrayLen( seen.repaired );
	checks = [
		[ "no ToolNotFoundError for default_api", !r.toolCalls.some( function( c ) { return c.isError && findNoCase( "default_api", serializeJSON( c.result ) ); } ) ],
		[ "default_api never recorded as a tool call", !r.toolCalls.some( function( c ) { return c.name == "default_api"; } ) ],
		[ "no tool_code text", !findNoCase( "tool_code", r.text ) ],
		[ "JavaScript was called with Workspace.listCollection", seen.code.some( function( c ) { return findNoCase( "Workspace.listCollection", c ); } ) ],
		[ "the final text names the marker", len( r.text ) && findNoCase( marker, r.text ) ]
	];
	for ( c in checks ) {
		say( "  [#c[ 2 ] ? 'pass' : 'FAIL'#] #c[ 1 ]#" );
	}
	say( "  repaired: #arrayLen( seen.repaired )#; tool calls: #arrayLen( r.toolCalls )#; answer: " & left( r.text, 160 ) );
}
say( "repairs across attempts: #repairs#" & ( repairs ? "" : " (Gemini used the real name this time)" ) );
</cfscript>
