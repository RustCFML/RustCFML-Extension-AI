<cfscript>
/**
 * An orchestrator with sub-agents as tools, a knowledge-base search tool and
 * a think tool, over many turns.
 * Mirrors Rig's examples/complex_agentic_loop_claude (Claude there; the
 * configured provider here). The knowledge base is the in-memory index.
 * The orchestrator's deadline covers its sub-agents' runs too, so it is
 * eight times RIG_TIMEOUT.
 */
include "_provider.cfm";

kb = new support.VectorIndex( embedModel ).addAll( [
	{ id = "kb1", document = { title = "Climate Change Effects", content = "Climate change is causing rising sea levels, more frequent extreme weather events, and shifts in ecosystems. Global temperatures have risen about 1.1°C since pre-industrial times." },
		texts = "Climate change is causing rising sea levels, more frequent extreme weather events, and shifts in ecosystems. Global temperatures have risen about 1.1°C since pre-industrial times." },
	{ id = "kb2", document = { title = "Renewable Energy Technologies", content = "Solar, wind, hydroelectric, and geothermal power are key renewable energy sources. Solar panel efficiency has improved significantly, with costs dropping by about 90% in the last decade." },
		texts = "Solar, wind, hydroelectric, and geothermal power are key renewable energy sources. Solar panel efficiency has improved significantly, with costs dropping by about 90% in the last decade." },
	{ id = "kb3", document = { title = "Sustainable Agriculture Practices", content = "Sustainable agriculture includes crop rotation, reduced tillage, integrated pest management, and precision farming, which reduce emissions and protect soil health." },
		texts = "Sustainable agriculture includes crop rotation, reduced tillage, integrated pest management, and precision farming, which reduce emissions and protect soil health." },
	{ id = "kb4", document = { title = "Carbon Capture Methods", content = "Carbon capture can be done through direct air capture, point-source capture at industrial facilities, and natural methods like reforestation and soil carbon sequestration." },
		texts = "Carbon capture can be done through direct air capture, point-source capture at industrial facilities, and natural methods like reforestation and soil carbon sequestration." }
] );

promptArg = { type = "object", properties = { prompt = { type = "string", description = "The prompt for the agent to call." } }, required = [ "prompt" ] };
subAgent = function( required string name, required string instructions ) {
	var a = model.agent().instructions( arguments.instructions );
	return {
		name = arguments.name,
		description = "Prompt a sub-agent to do a task for you." & chr( 10 ) & chr( 10 ) & "Agent name: #arguments.name#" & chr( 10 )
			& "Agent description: " & chr( 10 ) & "Agent system prompt: " & arguments.instructions,
		run = function( prompt ) { return a.run( arguments.prompt ).text; }
	};
};
agents = [
	subAgent( "research_agent", "You are a research assistant specializing in environmental science and sustainability. Find accurate, relevant information, cite your sources when possible, and stay accurate." ),
	subAgent( "data_analysis_agent", "You are a data analysis expert who interprets environmental data and trends. Explain what the data shows and note its limitations." ),
	subAgent( "recommendation_agent", "You are a sustainability consultant who gives practical, specific and feasible recommendations, weighing cost, difficulty and impact." )
];

orchestrator = model.agent()
	.instructions( "You are an environmental sustainability advisor. You have five tools: a knowledge base (search_vector_store), "
		& "a research agent, a data analysis agent, a think tool, and a recommendation agent. Work through them: retrieve from the "
		& "knowledge base, research, analyze, think, then recommend. Be concise." )
	.maxTurns( 15 )
	.timeout( val( envOr( "RIG_TIMEOUT", 120000 ) ) * 8 )
	.tool( "think", "Use the tool to think about something. It will not obtain new information or change the database, but just append the thought to the log. Use it when complex reasoning or some cache memory is needed.",
		{ type = "object", properties = { thought = { type = "string", description = "A thought to think about." } }, required = [ "thought" ] },
		function( thought ) { return arguments.thought; } )
	.tool( "search_vector_store", "Retrieves the most relevant documents from a vector store based on a query.",
		{ type = "object", properties = { query = { type = "string" }, samples = { type = "integer", minimum = 1 } }, required = [ "query", "samples" ] },
		function( query, samples = 5 ) { return kb.topN( arguments.query, arguments.samples ); } );
for ( a in agents ) {
	orchestrator.tool( a.name, a.description, promptArg, a.run );
}

query = "I'm a small business owner looking to reduce my company's carbon footprint. We have 25 employees in a 5000 sq ft office space "
	& "and a small fleet of 5 delivery vehicles. What are the most cost-effective sustainability measures we could implement in the "
	& "next 6-12 months? Try to stay concise.";
say( "==== Environmental sustainability advisor ====" );
say( "Query: " & query );
r = orchestrator.run( query );
say( chr( 10 ) & "Final Response:" & chr( 10 ) & r.text );
say();
for ( i = 1; i <= arrayLen( r.messages ); i++ ) {
	m = r.messages[ i ];
	detail = arrayLen( m.toolCalls ?: [] ) ? serializeJSON( m.toolCalls ) : left( m.content, 200 );
	say( "#uCase( left( m.role, 1 ) )##mid( m.role, 2, 20 )# [#i#]: #detail#" );
}
</cfscript>
