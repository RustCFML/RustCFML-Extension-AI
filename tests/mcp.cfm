<cfinclude template="support/assert.cfm">
<cfscript>
writeOutput( "MCP" & chr(10) );

check( "an MCP server's tools join the agent and run on the service thread", function() {
	var r = fake().model( "fake-chat" ).agent().mcp( BASE & "/mcp" ).run( "[[mcp]]" );
	eq( r.text, "Sum: 5", "text" );
	eq( r.toolCalls[1].name, "add", "name" );
} );

check( "a prefix keeps MCP tool names apart from local ones", function() {
	var r = fake().model( "fake-chat" ).agent().mcp( BASE & "/mcp", { prefix = "m_" } ).run( "[[mcp]]" );
	eq( r.toolCalls[1].name, "m_add", "name" );
	eq( r.text, "Sum: 5", "text" );
} );

check( "an unreachable MCP server is a clear error", function() {
	var msg = raises( "rig.connection", function() {
		fake().model( "fake-chat" ).agent().mcp( "http://127.0.0.1:1/mcp", { timeout = 3000 } ).run( "hi" );
	} );
	truthy( findNoCase( "127.0.0.1:1", msg ), msg );
} );

finish();
</cfscript>
