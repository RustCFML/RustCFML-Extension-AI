<cfscript>
/**
 * One judgement call on a support ticket: its route, its urgency, and the
 * probability of a duplicate settled charge.
 * Mirrors Rig's examples/typesafeai_triage. typesafe.ai's Jev returns
 * calibrated probabilities for questions about a JSON state; it is not a
 * chat API, so it is called with cfhttp here, as plain JSON. Needs
 * JEV_TOKEN; JEV_BASE_URL overrides https://api.typesafe.ai.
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

a = jev(
	{
		message = "My card shows two $49 charges after upgrading. Can you fix this?",
		recent_events = [ "One upgrade completed yesterday", "One $49 charge is settled; another $49 authorization is pending" ]
	},
	{
		route = { type = "choice", instructions = "Which support team should investigate this ticket?", criteria = {
			billing = "Charges, invoices, refunds, and subscriptions",
			technical = "Product errors and broken functionality",
			account = "Login, permissions, and account access" } },
		urgency = { type = "score", instructions = "How urgently does this ticket need attention, given its customer impact?", criteria = [
			"Routine question with no disruption", "Inconvenience with a workable alternative",
			"Significant disruption or unexpected charge", "Critical ongoing loss or complete service outage" ] },
		duplicate_charge = { type = "noul", instructions = "The evidence establishes that the customer has two settled charges for the same purchase." }
	}
);
say( "Route: " & a.route.choice );
say( "Route distribution: " & serializeJSON( a.route.probabilities ) );
say( "Route confidence: " & numberFormat( a.route.confidence, "0.000" ) );
say( "Urgency (expected rubric index): " & numberFormat( a.urgency.score, "0.000" ) );
say( "Urgency distribution: " & serializeJSON( a.urgency.probabilities ) );
say( "Urgency confidence: " & numberFormat( a.urgency.confidence, "0.000" ) );
say( "P(duplicate settled charge): " & numberFormat( a.duplicate_charge.noul, "0.000" ) );
</cfscript>
