<cfscript>
// What every platform's build has to prove about the INSTALLED .rcx, run by
// both workflows through .github/smoke.sh. A .rcx can be well-formed and still
// fail here: a library that will not load, a BIF that did not register, a
// cfml/ directory that was not mounted, a TLS stack that cannot verify a
// certificate on this operating system. None of that shows from packaging.
env = server.system.environment;
base = structKeyExists( env, "AI_TEST_BASE" ) ? env.AI_TEST_BASE : "";
if ( !len( base ) ) {
	throw( message = "AI_TEST_BASE is not set: run this through .github/smoke.sh" );
}

// 1. The library loaded and its BIFs registered.
try {
	v = aiVersion();
} catch ( any e ) {
	throw( message = "aiVersion() is not available, so the extension did not load: " & e.message );
}
writeOutput( "AI extension #v.extension#, powered by Rig #v.rig#" & chr(10) );

// 2. A model call over loopback HTTP, against tests/fake_provider.py: the
// service thread, the async runtime and the HTTP client, on this platform.
fake = AI( "openai-compatible", { baseUrl = base & "/v1", timeout = 20000 } );
said = fake.model( "fake-chat" ).chat( "hello" ).text;
if ( said != "echo: hello" ) {
	throw( message = "chat through the fake provider gave [#said#]" );
}
writeOutput( "chat: ok" & chr(10) );

// 3. Tools are CFML closures the extension calls back with the model's
// arguments by name, and a tool that throws is caught as a tool error
// (extension tier 4). Two calls in one turn, one of each. A host below tier 4
// does not get this far: it refuses to load the extension, so AI() is missing.
r = fake.model( "fake-chat" ).agent()
	.tool( "weather", "Current weather",
		{ type = "object", properties = { city = { type = "string" } }, required = [ "city" ] },
		function( city ) {
			if ( arguments.city == "Atlantis" ) {
				throw( message = "no data for Atlantis", type = "weather.missing" );
			}
			return "sunny in " & arguments.city;
		} )
	.run( "[[call:weather:{""city"":""Paris""}]] [[call:weather:{""city"":""Atlantis""}]]" );
if ( arrayLen( r.toolCalls ) != 2 || r.toolCalls[1].result != "sunny in Paris" ) {
	throw( message = "the closure tool did not run as expected: " & serializeJSON( r.toolCalls ) );
}
if ( !r.toolCalls[2].isError || !findNoCase( "no data for Atlantis", r.text ) ) {
	throw( message = "a throwing tool did not come back as a tool error: " & r.text );
}
writeOutput( "tools: ok (closure called back; a throwing tool became a tool error)" & chr(10) );

// 4. One HTTPS request to a public host. TLS here is rustls on ring with the
// operating system's certificate store, which is different code on every
// platform. Any HTTP reply (a 404, or a 401 for the dummy key) proves the
// handshake and certificate check worked; ai.connection is what a TLS failure
// looks like. The key is a dummy so that no key from the environment
// (OPENAI_COMPATIBLE_API_KEY) is ever sent to this host.
failure = {};
try {
	AI( "openai-compatible", { baseUrl = "https://api.github.com", apiKey = "not-a-key", timeout = 30000 } )
		.model( "none" ).chat( "hi" );
} catch ( any e ) {
	failure = { type = e.type, message = e.message };
}
if ( structIsEmpty( failure ) ) {
	throw( message = "expected an HTTP error from api.github.com, got an answer" );
}
if ( !listFindNoCase( "ai.provider,ai.auth,ai.rateLimit", failure.type ) ) {
	throw( message = "HTTPS failed on this platform: [#failure.type#] #failure.message#" );
}
writeOutput( "https: ok (verified TLS, then [#failure.type#] #listFirst( failure.message, chr(10) )#)" & chr(10) );

writeOutput( "smoke test passed" & chr(10) );
</cfscript>
