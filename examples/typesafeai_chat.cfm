<cfscript>
/**
 * Support triage in a terminal chat: each message is judged by Jev (route,
 * urgency, whether to ask a clarifying question) and the judgement picks the
 * next action; with RIG_JEV_AGENT=1 an agent writes the reply from it.
 * Commands: /reset, /quit.
 * Mirrors Rig's examples/typesafeai_chat (--agent is RIG_JEV_AGENT=1). Jev
 * is called with cfhttp, as in typesafeai_triage.cfm; the reply agent goes
 * through the extension. Needs JEV_TOKEN.
 */
include "_provider.cfm";

if ( !len( envOr( "JEV_TOKEN" ) ) ) {
	skip( "set JEV_TOKEN" );
}
jev = function( required struct state, required struct questions ) {
	cfhttp( url = envOr( "JEV_BASE_URL", "https://api.typesafe.ai" ) & "/v1/systemone", method = "POST", result = "local.res", timeout = 90 ) {
		cfhttpparam( type = "header", name = "Authorization", value = "Bearer " & envOr( "JEV_TOKEN" ) );
		cfhttpparam( type = "header", name = "Content-Type", value = "application/json" );
		cfhttpparam( type = "body", value = serializeJSON( { model = "jev-latest", state = arguments.state, questions = arguments.questions } ) );
	}
	if ( val( local.res.statusCode ) >= 300 ) {
		throw( type = "jev", message = "Jev answered #local.res.statusCode#: #left( local.res.fileContent, 300 )#" );
	}
	return deserializeJSON( local.res.fileContent ).answers;
};
questions = {
	route = { type = "choice", instructions = "Select the most useful support route for the current message, using history for context.", criteria = {
		billing = "Charges, subscriptions, invoices, and refunds",
		technical = "Errors, outages, and broken product functionality",
		general = "Other requests, unclear intent, and conversation" } },
	urgency = { type = "score", instructions = "How urgent is the current request based on the evidence in the conversation?", criteria = [
		"Routine conversation or question; no disruption", "Inconvenience with a workaround",
		"Significant disruption or unexpected charge", "Critical ongoing loss or complete outage" ] },
	clarification = { type = "noul", instructions = "A focused clarifying question is needed before useful support advice can be given." }
};
policies = {
	clarify = "Ask one focused question about the user's goal or missing evidence.",
	billing = "Help investigate charges and subscriptions; distinguish pending authorizations from settled charges.",
	technical = "Suggest reversible troubleshooting steps suited to the reported error.",
	general = "Respond conversationally and help the user clarify what they need."
};
withAgent = envOr( "RIG_JEV_AGENT" ) == "1";

say( "Support triage with Jev. Type a message; /reset clears the history, /quit leaves." );
say( withAgent ? "An agent writes each reply from Jev's judgement." : "Each reply is the next action Jev's judgement suggests." );
history = [];
while ( true ) {
	line = ask( "you> " );
	if ( line == "" || line == "/quit" ) {
		break;
	}
	if ( line == "/reset" ) {
		history = [];
		continue;
	}
	try {
		a = jev( { product = "A hosted document workspace", history = history, current_message = line }, questions );
	} catch ( any e ) {
		say( "jev failed: " & e.message );
		continue;
	}
	say( "jev> #a.route.choice#; concentration #numberFormat( a.route.confidence, '0.000' )#; probabilities #serializeJSON( a.route.probabilities )#" );
	say( "     urgency #numberFormat( a.urgency.score, '0.000' )#/3; probabilities #serializeJSON( a.urgency.probabilities )#; P(clarify) #numberFormat( a.clarification.noul, '0.000' )#" );
	policy = ( a.clarification.noul >= 0.7 || a.route.confidence < 0.6 ) ? policies.clarify : policies[ a.route.choice ];
	if ( withAgent ) {
		messages = [];
		for ( h in history ) {
			arrayAppend( messages, { role = "user", content = h.user } );
			arrayAppend( messages, { role = "assistant", content = h.assistant } );
		}
		try {
			reply = model.agent()
				.instructions( "You support a hosted document workspace. #policy# You have no account access or tools; never claim to change "
					& "settings or issue refunds. Be concise. The routing decision is advisory and may be mistaken." )
				.run( line, { messages = messages, timeout = 90000 } ).text;
		} catch ( any e ) {
			say( "agent failed: " & e.message );
			continue;
		}
	} else {
		reply = "Suggested next action: " & policy;
	}
	say( "assistant> " & reply );
	arrayAppend( history, { user = line, assistant = reply } );
	if ( arrayLen( history ) > 8 ) {
		arrayDeleteAt( history, 1 );
	}
}
</cfscript>
