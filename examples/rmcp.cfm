<cfscript>
/**
 * An agent with an MCP server's tools, over Streamable HTTP.
 * Mirrors Rig's examples/rmcp: main.rs starts its own server with a `sum`
 * tool and a memo resource; bin/remote.rs connects to any server. Here the
 * server is RIG_MCP_URL (MCP_AUTH_TOKEN is sent as a bearer token). The
 * extension uses MCP tools, not resources, so the memo is given as a
 * document instead.
 */
include "_provider.cfm";

mcpUrl = envOr( "RIG_MCP_URL" );
if ( !len( mcpUrl ) ) {
	skip( "set RIG_MCP_URL to a Streamable HTTP MCP server (one with a sum tool for the first two prompts)" );
}
options = {};
if ( len( envOr( "MCP_AUTH_TOKEN" ) ) ) {
	options.headers = { Authorization = "Bearer " & envOr( "MCP_AUTH_TOKEN" ) };
}
names = function( r ) { return arrayToList( r.toolCalls.map( function( c ) { return c.name; } ), ", " ); };

memo = { title = "launch memo", text = "The launch moved to the 14th. Ship 37 crates." };
owned = model.agent()
	.instructions( "Answer with the calculator's tools and the memo you are given." )
	.mcp( mcpUrl, options );
r = owned.run( "How many crates ship, plus 5?", { maxTurns = 3, documents = [ memo ] } );
say( "Owned connection: #r.text# (tools: #names( r )#)" );

r = model.agent().instructions( "Use the calculator's tools." ).mcp( mcpUrl, options ).run( "What is 2+5?", { maxTurns = 3 } );
say( "Managed tools: #r.text# (tools: #names( r )#)" );

r = model.agent().instructions( "Answer with the help of the MCP server's tools." ).mcp( mcpUrl, options )
	.run( envOr( "RIG_MCP_PROMPT", "Which tools do you have? Call the most useful one once and report what it returned." ), { maxTurns = 5 } );
say( "Remote: #r.text# (tools: #names( r )#)" );
</cfscript>
