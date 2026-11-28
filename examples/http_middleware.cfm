<cfscript>
/**
 * Adding an HTTP header to every request a provider sends.
 * Mirrors Rig's examples/http_middleware, which also logs each request's
 * size and reads the reply's rate-limit and request-id headers. The
 * extension has the header (the provider's headers option) but no observer
 * of the HTTP exchange, so this prints what a result does carry: the reply's
 * id from raw, and the usage. AI_EXTRA_HEADER is name=value (default
 * anthropic-beta=token-efficient-tools-2025-02-19, as Rig sends).
 */
include "_provider.cfm";

header = listToArray( envOr( "AI_EXTRA_HEADER", "anthropic-beta=token-efficient-tools-2025-02-19" ), "=" );
options = providerOptions( conf.provider, conf.baseUrl, conf.apiKey );
options.headers = { "#header[ 1 ]#" = header[ 2 ] ?: "" };
withHeader = AI( conf.provider, options ).model( conf.model );

r = withHeader.agent().instructions( "You are a helpful assistant." ).run( "What is 2 + 2?", { raw = true } );
say( "→ every request carried #header[ 1 ]#: #header[ 2 ] ?: ''#" );
say( "← reply id: #isStruct( r.raw ) ? ( r.raw.id ?: '(none)' ) : '(none)'#, usage #r.usage.inputTokens# in / #r.usage.outputTokens# out" );
say( "Response: " & r.text );
</cfscript>
