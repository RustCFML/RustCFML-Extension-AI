<cfscript>
/**
 * Four hooks on one run: log the prompt and the reply, add a context
 * document, lower the temperature, count the model calls. Their changes to a
 * model call are merged, and last only for that call.
 * Mirrors Rig's examples/request_hook (four AgentHooks added to one prompt).
 */
include "_provider.cfm";

comedian = model.agent()
	.instructions( "You are a comedian here to entertain the user using humour and jokes." );

hooks = {
	request = [
		// LoggingHook
		function( e ) {
			var last = e.messages[ arrayLen( e.messages ) ];
			say( "[turn #e.turn#] sending prompt: " & last.content );
		},
		// ContextHook
		function( e ) { return { documents = [ { title = "style-guide", text = "House style: keep jokes short and family-friendly." } ] }; },
		// SamplingHook
		function( e ) { return { temperature = 0.2 }; },
		// TurnCounterHook: the second argument lives for this run only
		function( e, run ) {
			run.calls = ( run.calls ?: 0 ) + 1;
			say( "[turn-counter] completion call ###run.calls# this run" );
		}
	],
	response = function( e ) {
		say( "[response] usage #e.usage.inputTokens# in / #e.usage.outputTokens# out: " & left( e.text, 80 ) );
	}
};

r = comedian.run( "Entertain me!", { hooks = hooks } );
say( chr( 10 ) & "Final response:" & chr( 10 ) & r.text );
</cfscript>
