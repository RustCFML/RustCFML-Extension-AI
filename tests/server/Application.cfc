/**
 * The cross-request check (tests/run.sh serves this over a Unix socket).
 *
 * An agent built once in onApplicationStart, with a closure tool, is run by
 * later requests. Lucee's semantics are the bar: the closure's captured local
 * stays alive, `application` is the application's, and `request` is the
 * request that is running the agent now, not the one that built it.
 */
component {
	this.name = "rigCrossRequestTest";

	function onApplicationStart() {
		var greeting = "kept:";
		application.hits = 0;
		application.agent = AI( "openai-compatible", { baseUrl = server.system.environment.RIG_TEST_BASE & "/v1", timeout = 10000 } )
			.model( "fake-chat" ).agent()
			.tool( "weather", "Current weather", { type = "object", properties = { city = { type = "string" } } }, function( city ) {
				application.hits++;
				return greeting & arguments.city & "@" & request.reqId;
			} );
		return true;
	}
}
