<cfscript>
/**
 * An agent through a LiteLLM proxy's OpenAI-compatible Chat Completions API.
 * Mirrors Rig's examples/litellm. LITELLM_API_KEY is required ("unused" for
 * a proxy without keys); LITELLM_BASE_URL defaults to
 * http://localhost:4000/v1 and LITELLM_MODEL to rig-chat. Rig's
 * examples/litellm/config.yaml sets up such a proxy.
 */
include "_provider.cfm";

if ( !len( envOr( "LITELLM_API_KEY" ) ) ) {
	skip( "set LITELLM_API_KEY (any value for a proxy without keys) and start a LiteLLM proxy" );
}
proxy = AI( "openai-compatible", {
	baseUrl = envOr( "LITELLM_BASE_URL", "http://localhost:4000/v1" ),
	apiKey = envOr( "LITELLM_API_KEY" ),
	timeout = val( envOr( "RIG_TIMEOUT", 120000 ) )
} );

say( proxy.model( envOr( "LITELLM_MODEL", "rig-chat" ) ).agent()
	.instructions( "You are a helpful assistant. Keep your answers concise." )
	.run( "Explain what an LLM gateway does in one sentence." ).text );
</cfscript>
