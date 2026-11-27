<cfscript>
// Shared by every test file: `check()` runs one labelled assertion block and
// keeps going; `finish()` throws if any failed, so the CLI exits non-zero and
// tests/run.sh sees it.
request.failures = 0;
request.passes = 0;
BASE = structKeyExists( server.system.environment, "RIG_TEST_BASE" ) ? server.system.environment.RIG_TEST_BASE : "";
if ( !len( BASE ) ) {
	throw( message = "RIG_TEST_BASE is not set: run the suite with tests/run.sh" );
}

function check( required string label, required any body ) {
	try {
		arguments.body();
		request.passes++;
		writeOutput( "  ok    " & arguments.label & chr(10) );
	} catch ( any e ) {
		request.failures++;
		writeOutput( "  FAIL  " & arguments.label & " -> [" & e.type & "] " & e.message & chr(10) );
	}
}

function eq( required any actual, required any expected, string what = "value" ) {
	if ( compare( toString( arguments.actual ), toString( arguments.expected ) ) != 0 ) {
		throw( message = "#arguments.what#: expected [#arguments.expected#] got [#arguments.actual#]" );
	}
}

function truthy( required any cond, required string what ) {
	if ( !arguments.cond ) {
		throw( message = arguments.what );
	}
}

/** Run `body`, expecting it to throw an error of `type`; returns the message. */
function raises( required string type, required any body ) {
	try {
		arguments.body();
	} catch ( any e ) {
		if ( e.type != arguments.type ) {
			throw( message = "expected a [#arguments.type#] error, got [#e.type#]: #e.message#" );
		}
		return e.message;
	}
	throw( message = "expected a [#arguments.type#] error, but nothing was thrown" );
}

function finish() {
	writeOutput( chr(10) & "  #request.passes# passed, #request.failures# failed" & chr(10) );
	if ( request.failures ) {
		throw( message = "#request.failures# check(s) failed" );
	}
}

/** The fake provider as a generic OpenAI-compatible server. */
function fake( struct options = {} ) {
	var o = { baseUrl = BASE & "/v1", timeout = 10000 };
	structAppend( o, arguments.options, true );
	return AI( "openai-compatible", o );
}
</cfscript>
