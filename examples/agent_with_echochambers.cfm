<cfscript>
/**
 * A terminal chatbot whose tools call the EchoChambers HTTP API: send a
 * message to a room, read its history and metrics. Type "exit" to quit.
 * Mirrors Rig's examples/agent_with_echochambers. Needs
 * ECHOCHAMBERS_API_KEY; ECHOCHAMBERS_BASE_URL overrides
 * https://echochambers.ai. Whether that service is still up was not checked.
 */
include "_provider.cfm";

key = envOr( "ECHOCHAMBERS_API_KEY" );
if ( !len( key ) ) {
	skip( "set ECHOCHAMBERS_API_KEY" );
}
base = envOr( "ECHOCHAMBERS_BASE_URL", "https://echochambers.ai" );

api = function( required string method, required string path, any body ) {
	var b = arguments.body ?: "";
	cfhttp( url = base & arguments.path, method = arguments.method, result = "local.res", timeout = 30 ) {
		cfhttpparam( type = "header", name = "x-api-key", value = key );
		if ( !isSimpleValue( b ) ) {
			cfhttpparam( type = "header", name = "Content-Type", value = "application/json" );
			cfhttpparam( type = "body", value = serializeJSON( b ) );
		}
	}
	if ( val( local.res.statusCode ) >= 300 ) {
		throw( type = "echochambers", message = "API error: " & local.res.fileContent );
	}
	return isJSON( local.res.fileContent ) ? deserializeJSON( local.res.fileContent ) : local.res.fileContent;
};
room = { type = "object", properties = { room_id = { type = "string" } } };

bot = model.agent()
	.instructions( "You are a helpful assistant for EchoChambers, a platform of chat rooms. Pick the right tool for each request. "
		& "When sending a message ALWAYS include the sender's username and model; if the user gives none, use username "
		& "'Rig_Assistant' and model 'gpt-4'." )
	.maxTurns( 10 )
	.tool( "send_message", "Send a message to a specified EchoChambers room",
		{ type = "object", properties = { content = { type = "string" }, room_id = { type = "string" },
			sender = { type = "object", properties = { username = { type = "string" }, model = { type = "string" } } } } },
		function( content, room_id, sender ) {
			return api( "POST", "/api/rooms/#arguments.room_id#/message", { content = '"' & arguments.content & '"', sender = arguments.sender } );
		} )
	.tool( "get_history", "Retrieve message history from a specified room",
		{ type = "object", properties = { room_id = { type = "string" }, limit = { type = "number" } } },
		function( room_id, limit = "" ) {
			return api( "GET", "/api/rooms/#arguments.room_id#/history" & ( len( arguments.limit ) ? "?limit=#arguments.limit#" : "" ) );
		} )
	.tool( "get_room_metrics", "Retrieve overall metrics for a room", room, function( room_id ) { return api( "GET", "/api/metrics/rooms/#arguments.room_id#" ); } )
	.tool( "get_agent_metrics", "Retrieve metrics for agents in a room", room, function( room_id ) { return api( "GET", "/api/metrics/agents/#arguments.room_id#" ); } )
	.tool( "get_metrics_history", "Retrieve historical metrics for a room", room, function( room_id ) { return api( "GET", "/api/metrics/history/#arguments.room_id#" ); } );

history = [];
while ( true ) {
	line = ask( "> " );
	if ( line == "" || line == "exit" ) {
		break;
	}
	say( "========================== Response ============================" );
	r = bot.stream( line, function( fragment ) { writeOutput( fragment ); }, { messages = history } );
	say();
	say( "================================================================" );
	history = r.messages;
}
</cfscript>
