<cfscript>
/**
 * Tool-call arguments streamed fragment by fragment: on one raw model call,
 * then through an agent run, with an optional stop part-way through a call.
 * Mirrors Rig's examples/agent_tool_call_streaming. Its "core" mode is one
 * streamed completion with the calls left unrun, which step() is here; its
 * "agent" mode is a streamed run. The toolCallStart/Delta/End hooks see the
 * pieces, and the partial arguments parsed so far.
 *
 *   RIG_STREAM_MODE   core | agent | both (default)
 *   RIG_STOP_AFTER    stop the agent run after this many argument fragments
 *
 * Rig's flag for Anthropic's tool-input streaming has no counterpart; set
 * the provider's anthropicBeta option instead.
 */
include "_provider.cfm";

files = {};
executed = [];
mode = envOr( "RIG_STREAM_MODE", "both" );
stopAfter = val( envOr( "RIG_STOP_AFTER", 0 ) );
started = getTickCount();
stamp = function() { return "[#getTickCount() - started#ms]"; };

/** JSON with its keys sorted, so two values compare by content, not key order. */
canonical = function( v ) {
	if ( isStruct( arguments.v ) ) {
		var keys = structKeyArray( arguments.v );
		arraySort( keys, "textnocase" );
		var parts = [];
		for ( var k in keys ) {
			arrayAppend( parts, serializeJSON( lCase( k ) ) & ":" & canonical( arguments.v[ k ] ) );
		}
		return "{" & arrayToList( parts ) & "}";
	}
	if ( isArray( arguments.v ) ) {
		return "[" & arrayToList( arguments.v.map( function( x ) { return canonical( x ); } ) ) & "]";
	}
	return serializeJSON( arguments.v );
};

prompt = "Make both tool calls in one turn. Use write_file to save three short paragraphs to notes/streaming.md explaining "
	& "why streaming tool-call arguments helps a UI. Use add to compute 1234 + 5678. Then reply with one sentence giving the sum.";

streamer = function() {
	var fragments = {};
	var a = model.agent()
		.instructions( "You are a careful assistant. Use the tools you are given. When asked for several tool calls, make them all in one turn." )
		.maxTokens( 4096 )
		.maxTurns( 3 )
		.tool( "write_file", "Write text content to a file at a relative path, replacing it.",
			{ type = "object", properties = { path = { type = "string", description = "Relative file path" }, content = { type = "string", description = "The whole file content" } }, required = [ "path", "content" ] },
			function( path, content ) {
				if ( !len( arguments.path ) ) throw( type = "write_file", message = "the path is empty" );
				files[ arguments.path ] = arguments.content;
				arrayAppend( executed, "write_file" );
				return "wrote #len( arguments.content )# bytes to #arguments.path#";
			} )
		.tool( "add", "Add the integers x and y.",
			{ type = "object", properties = { x = { type = "integer" }, y = { type = "integer" } }, required = [ "x", "y" ] },
			function( x, y ) { arrayAppend( executed, "add" ); return arguments.x + arguments.y; } )
		.on( "toolCallStart", function( e ) { say( "#stamp()# part #e.index#: tool call starts: #e.name#" ); } )
		.on( "toolCallDelta", function( e, run ) {
			fragments[ e.index ] = ( fragments[ e.index ] ?: "" ) & e.delta;
			say( "#stamp()# part #e.index#: #serializeJSON( e.delta )# → #left( serializeJSON( e.partial ), 100 )#" );
			run.fragments = ( run.fragments ?: 0 ) + 1;
			if ( stopAfter && run.fragments >= stopAfter ) {
				return { stop = "stopped after #run.fragments# argument fragments" };
			}
		} )
		.on( "toolCallEnd", function( e ) {
			var joined = fragments[ e.index ] ?: "";
			var same = isJSON( joined ) && canonical( deserializeJSON( joined ) ) == canonical( e.args );
			say( "#stamp()# part #e.index#: ends: #e.id# #left( serializeJSON( e.args ), 100 )# (fragments join to the final arguments: #same#)" );
		} )
		.on( "reasoningDelta", function( e ) { say( "#stamp()# reasoning: " & e.text ); } );
	return a;
};

if ( mode == "core" || mode == "both" ) {
	say( "== core: one streamed model call, calls left unrun" );
	s = streamer().step( prompt, "", { /* one model call */ } );
	say( "pending: " & arrayToList( s.pending.map( function( p ) { return p.name; } ) ) );
}

if ( mode == "agent" || mode == "both" ) {
	say( chr( 10 ) & "== agent: a streamed run" );
	r = streamer()
		.on( "toolCall", function( e ) { say( "started call: #e.name#" ); } )
		.on( "toolResult", function( e ) { say( "tool result for #e.name#: #e.result#" ); } )
		.on( "response", function( e ) { say( chr( 10 ) & "completion call finished: #e.usage.outputTokens# output tokens" ); } )
		.stream( prompt, function( fragment ) { writeOutput( fragment ); } );
	say();
	if ( r.stopReason == "stopped" ) {
		say( "stopped: #r.stopDetail#; executed: [#arrayToList( executed )#]" );
		if ( arrayLen( executed ) ) {
			throw( type = "example.streaming", message = "a tool ran after the stop" );
		}
	} else {
		say( "final answer: " & r.text );
	}
	say( "executed: [#arrayToList( executed )#]" );
	for ( f in files ) {
		say( "#f#: #len( files[ f ] )# bytes" );
	}
}
</cfscript>
