<cfscript>
/**
 * Two agents debate for four rounds, each keeping its own history.
 * Mirrors Rig's examples/debate (OpenAI against Cohere). Here both sides use
 * the configured provider, unless AI_DEBATE_PROVIDER / AI_DEBATE_MODEL /
 * AI_DEBATE_BASE_URL / AI_DEBATE_API_KEY name another for side B.
 */
include "_provider.cfm";

stance = function( required string word ) {
	return "You believe that religion is a #arguments.word# concept. This could be for security, financial, ethical, philosophical, "
		& "metaphysical, religious or any kind of other reason. You choose what your arguments are. I will argue against you and you "
		& "must rebuke me and try to convince me that I am wrong. Make your statements short and concise.";
};
sideA = model.agent().instructions( stance( "useful" ) );
modelB = model;
if ( len( envOr( "AI_DEBATE_PROVIDER" ) ) ) {
	p = envOr( "AI_DEBATE_PROVIDER" );
	modelB = AI( p, providerOptions( p, envOr( "AI_DEBATE_BASE_URL" ), envOr( "AI_DEBATE_API_KEY" ) ) ).model( envOr( "AI_DEBATE_MODEL", conf.model ) );
}
sideB = modelB.agent().instructions( stance( "harmful" ) );

historyA = [];
historyB = [];
last = "";
for ( round = 1; round <= 4; round++ ) {
	a = sideA.run( round == 1 ? "Plead your case!" : last, { messages = historyA } );
	historyA = a.messages;
	say( "A:" & chr( 10 ) & a.text );
	say( repeatString( "=", 60 ) );

	b = sideB.run( a.text, { messages = historyB } );
	historyB = b.messages;
	last = b.text;
	say( "B:" & chr( 10 ) & b.text );
	say( repeatString( "=", 60 ) );
}
</cfscript>
