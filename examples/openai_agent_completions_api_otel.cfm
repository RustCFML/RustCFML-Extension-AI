<cfscript>
/**
 * An agent on OpenAI's Chat Completions API rather than its default
 * Responses API.
 * Mirrors Rig's examples/openai_agent_completions_api_otel, minus the
 * OpenTelemetry tracing, which is Rust's tracing stack. Needs
 * OPENAI_API_KEY; OPENAI_BASE_URL and OPENAI_MODEL are optional.
 */
include "_provider.cfm";

if ( !len( envOr( "OPENAI_API_KEY" ) ) ) {
	skip( "set OPENAI_API_KEY" );
}
options = { api = "chat", apiKey = envOr( "OPENAI_API_KEY" ) };
if ( len( envOr( "OPENAI_BASE_URL" ) ) ) {
	options.baseUrl = envOr( "OPENAI_BASE_URL" );
}
openai = AI( "openai", options );
say( "api: " & openai.info().api );
say( "GPT-4o: " & openai.model( envOr( "OPENAI_MODEL", "gpt-4o" ) ).agent()
	.instructions( "You are a helpful assistant" )
	.run( "Hello world!" ).text );
</cfscript>
