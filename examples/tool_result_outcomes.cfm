<cfscript>
/**
 * Tool failures classified and acted on: a fatal disk error stops the run,
 * a recoverable network error goes back to the model, which explains it.
 * Mirrors Rig's examples/tool_result_outcomes: a request hook forces the
 * tool on the first turn, a recorder hook keeps a ledger of failures, and a
 * policy hook stops the run on a fatal one. RIG_PROBE_MODE is fatal
 * (default) or recoverable.
 *
 * The tool throws an error whose type carries the failure's code; the model
 * sees the message, and the hooks see the code.
 */
include "_provider.cfm";

mode = envOr( "RIG_PROBE_MODE", "fatal" );
if ( !listFind( "fatal,recoverable", mode ) ) {
	skip( "RIG_PROBE_MODE is fatal or recoverable" );
}

failures = {
	read_disk = { type = "EIO", message = "disk read failed for /data/archive.bin", resource = "/data/archive.bin", kind = "other" },
	connect_network = { type = "ENETUNREACH", message = "network is unreachable for backup.example.net", resource = "backup.example.net", kind = "network" }
};

probe = model.agent()
	.instructions( "Follow the user's requested system_probe operation exactly." )
	.maxTurns( 2 )
	.tool( "system_probe", "Run a simulated system operation. Use read_disk for disk access or connect_network for remote access.",
		{ type = "object", properties = { operation = { type = "string", enum = [ "read_disk", "connect_network" ] } }, required = [ "operation" ] },
		function( operation ) {
			var f = failures[ arguments.operation ];
			throw( type = f.type, message = f.message );
		} )
	// ForceSystemProbeOnFirstTurn
	.on( "request", function( e ) { if ( e.turn == 1 ) return { toolChoice = "system_probe" }; } )
	// FailureRecorder: a ledger in the run's own struct
	.on( "toolResult", function( r, run ) {
		if ( !r.isError ) return;
		var f = failures[ r.args.operation ] ?: { kind = "other", type = "", resource = "?" };
		say( "[recorder] system_probe #r.args.operation# failed: kind=#f.kind#, code=#f.type#, resource=#f.resource#" );
		run.ledger = run.ledger ?: {};
		run.ledger[ r.id ] = f;
	} )
	// FatalFailurePolicy
	.on( "toolResult", function( r, run ) {
		var f = ( run.ledger ?: {} )[ r.id ] ?: {};
		if ( ( f.kind ?: "" ) == "other" && ( f.type ?: "" ) == "EIO" ) {
			return { stop = "fatal disk I/O failure from system_probe (#f.resource#)" };
		}
		if ( r.isError ) say( "[policy] recoverable failure; returning feedback to the model" );
	} );

operation = mode == "fatal" ? "read_disk" : "connect_network";
say( "Running simulated #operation# path" );
prompt = mode == "fatal"
	? "Use system_probe with read_disk exactly once, then report the result."
	: "Use system_probe with connect_network exactly once, then explain the failure without retrying.";
r = probe.run( prompt );
if ( r.stopReason == "stopped" ) {
	say( chr( 10 ) & "the run was cancelled: " & r.stopDetail );
} else {
	say( chr( 10 ) & "Final response:" & chr( 10 ) & r.text );
}
</cfscript>
