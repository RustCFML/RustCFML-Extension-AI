<cfinclude template="support/assert.cfm">
<cfscript>
writeOutput( "hooks, budgets, steps and per-turn usage" & chr(10) );

cityTool = { type = "object", properties = { city = { type = "string" } }, required = [ "city" ] };
weather = function( city ) { return "sunny in " & arguments.city; };

check( "a toolCall hook sees each call before it runs and can deny it", function() {
	var seen = [];
	var r = fake().model( "fake-chat" ).agent()
		.tool( "weather", "w", cityTool, weather )
		.on( "toolCall", function( e ) {
			arrayAppend( seen, e.name & ":" & e.args.city & "@" & e.turn );
			if ( e.args.city == "Atlantis" ) return { deny = "no such city" };
		} )
		.run( "[[call:weather:{""city"":""Paris""}]] [[call:weather:{""city"":""Atlantis""}]]" );
	eq( arrayToList( seen ), "weather:Paris@1,weather:Atlantis@1", "the hook saw both, in order" );
	eq( r.text, "Results: sunny in Paris | no such city", "the denial reached the model" );
	truthy( r.toolCalls[2].isError, "a denial is recorded as an error" );
} );

check( "a toolCall hook can rewrite the arguments or answer without running", function() {
	var ran = [];
	var r = fake().model( "fake-chat" ).agent()
		.tool( "weather", "w", cityTool, function( city ) { arrayAppend( ran, arguments.city ); return "ran " & arguments.city; } )
		.on( "toolCall", function( e ) {
			if ( e.args.city == "paris" ) return { args = { city = "Paris" } };
			if ( e.args.city == "Cached" ) return { result = "from the cache" };
		} )
		.run( "[[call:weather:{""city"":""paris""}]] [[call:weather:{""city"":""Cached""}]]" );
	eq( arrayToList( ran ), "Paris", "only the rewritten call ran" );
	eq( r.text, "Results: ran Paris | from the cache", "text" );
	eq( r.toolCalls[1].args.city, "Paris", "the record has the rewritten args" );
} );

check( "a toolCall hook that stops ends the run with stopReason stopped, nothing run", function() {
	var ran = 0;
	var r = fake().model( "fake-chat" ).agent()
		.tool( "weather", "w", cityTool, function( city ) { ran++; return "x"; } )
		.on( "toolCall", function( e ) { return { stop = "aborted by the reviewer" }; } )
		.run( "[[call:weather:{""city"":""Paris""}]]" );
	eq( r.stopReason, "stopped", "stopReason" );
	eq( r.stopDetail, "aborted by the reviewer", "stopDetail" );
	eq( ran, 0, "nothing ran" );
} );

check( "the second argument is one struct for the whole run, fresh for the next", function() {
	var counts = [];
	var agent = fake().model( "fake-chat" ).agent()
		.tool( "weather", "w", cityTool, weather )
		.on( "toolCall", function( e, run ) {
			run.calls = ( run.calls ?: 0 ) + 1;
		} )
		.on( "end", function( e, run ) { arrayAppend( counts, run.calls ?: 0 ); } );
	agent.run( "[[call:weather:{""city"":""A""}]] [[call:weather:{""city"":""B""}]]" );
	agent.run( "[[call:weather:{""city"":""C""}]]" );
	eq( arrayToList( counts ), "2,1", "counts per run" );
} );

check( "a toolResult hook can replace what the model sees, or stop the run", function() {
	var r = fake().model( "fake-chat" ).agent()
		.tool( "weather", "w", cityTool, weather )
		.on( "toolResult", function( e ) { return { result = uCase( e.result ) }; } )
		.run( "[[call:weather:{""city"":""Rome""}]]" );
	eq( r.text, "Results: SUNNY IN ROME", "replaced" );
	var r2 = fake().model( "fake-chat" ).agent()
		.tool( "weather", "w", cityTool, function( city ) { throw( message = "disk read failed", type = "EIO" ); } )
		.on( "toolResult", function( e ) { if ( e.isError && findNoCase( "EIO", e.result ) ) return { stop = "fatal: " & e.result }; } )
		.run( "[[call:weather:{""city"":""Rome""}]]" );
	eq( r2.stopReason, "stopped", "stopReason" );
	truthy( findNoCase( "disk read failed", r2.stopDetail ), r2.stopDetail );
	eq( r2.turns, 1, "the model was not asked again" );
} );

check( "needsApproval can be a function of the call's arguments", function() {
	var agent = fake().model( "fake-chat" ).agent().tool( "transfer", "Move money",
		{ type = "object", properties = { amount = { type = "number" } } },
		{ handler = function( amount ) { return "sent " & arguments.amount; },
		  needsApproval = function( amount ) { return arguments.amount > 1000; } } );
	var small = agent.run( "[[call:transfer:{""amount"":100}]]" );
	eq( small.text, "Results: sent 100", "a small transfer runs" );
	var big = agent.run( "[[call:transfer:{""amount"":5000}]]" );
	eq( big.stopReason, "approval", "a big one waits" );
	eq( big.pending[1].args.amount, 5000, "pending" );
	var done = agent.resume( big.messages, { approve = true } );
	eq( done.text, "Results: sent 5000", "approved later" );
	eq( agent.describe().tools[1].needsApproval, "function", "describe()" );
} );

check( "a needsApproval check that throws ends the run, naming the tool", function() {
	var msg = raises( "policy.broken", function() {
		fake().model( "fake-chat" ).agent().tool( "transfer", "Move money",
			{ type = "object", properties = { amount = { type = "number" } } },
			{ handler = function( amount ) { return "sent"; },
			  needsApproval = function( amount ) { throw( message = "no policy loaded", type = "policy.broken" ); } } )
			.run( "[[call:transfer:{""amount"":5}]]" );
	} );
	truthy( findNoCase( "the needsApproval check for [transfer] failed: no policy loaded", msg ), msg );
} );

check( "a toolCall hook can approve a gated call, or pause an ordinary one", function() {
	var agent = fake().model( "fake-chat" ).agent()
		.tool( "weather", "w", cityTool, { handler = weather, needsApproval = true } )
		.on( "toolCall", function( e ) { return e.args.city == "Safe" ? { approve = true } : { pause = true }; } );
	eq( agent.run( "[[call:weather:{""city"":""Safe""}]]" ).text, "Results: sunny in Safe", "auto-approved" );
	var paused = fake().model( "fake-chat" ).agent()
		.tool( "weather", "w", cityTool, weather )
		.on( "toolCall", function( e ) { return { pause = true }; } )
		.run( "[[call:weather:{""city"":""Oslo""}]]" );
	eq( paused.stopReason, "approval", "paused" );
} );

check( "a request hook patches one model call: forcing a tool on the first turn only", function() {
	var choices = [];
	var r = fake().model( "fake-chat" ).agent()
		.tool( "weather", "w", cityTool, weather )
		.on( "request", function( e ) {
			arrayAppend( choices, e.turn );
			if ( e.turn == 1 ) return { toolChoice = "required", params = { marker = "first" } };
		} )
		.run( "[[call:weather:{""city"":""Kyiv""}]]" );
	eq( arrayToList( choices ), "1,2", "the hook ran before each call" );
	eq( r.text, "Results: sunny in Kyiv", "text" );
	var p = fake().model( "fake-chat" ).agent()
		.on( "request", function( e ) { return { params = { marker = "turn" & e.turn } }; } )
		.run( "[[params]]" );
	eq( deserializeJSON( p.text ).marker, "turn1", "params reached the body" );
} );

check( "a request hook's documents reach that call, and only that call", function() {
	var r = fake().model( "fake-chat" ).agent()
		.on( "request", function( e ) { return { documents = [ { title = "ctx", text = "RETRIEVED-CONTEXT " } ] }; } )
		.run( "question" );
	eq( r.text, "echo: RETRIEVED-CONTEXT question", "the document went with the prompt" );
	truthy( !structKeyExists( r.messages[ 1 ], "documents" ), "the stored conversation does not keep it" );
} );

check( "a request hook can route a turn to another model, by name or by object", function() {
	var r = fake().model( "fake-chat" ).agent()
		.on( "request", function( e ) { return { model = "fake-strong" }; } )
		.run( "hello" );
	eq( r.model, "fake-strong", "by name, on the same provider" );
	var claude = AI( "anthropic", { apiKey = "k", baseUrl = BASE, timeout = 10000 } ).model( "claude-test", { maxTokens = 100 } );
	var r2 = fake().model( "fake-chat" ).agent()
		.on( "request", function( e ) { if ( e.turn == 1 ) return { model = claude }; } )
		.run( "[[route]]" );
	eq( r2.text, "route: anthropic-messages", "by object, across providers" );
} );

check( "a response hook can retry with feedback, keeping the rejected reply", function() {
	var r = fake().model( "fake-chat" ).agent()
		.on( "response", function( e ) { if ( e.turn == 1 ) return { retry = "Replace that." }; } )
		.run( "[[recall]] go" );
	eq( r.turns, 2, "two model calls" );
	eq( r.text, "history: 3 messages; first: [[recall]] go", "user, rejected reply, feedback" );
	var again = fake().model( "fake-chat" ).agent()
		.on( "response", function( e ) { if ( e.turn == 1 ) return { retry = true }; } )
		.run( "[[recall]] go" );
	eq( again.text, "history: 1 messages; first: [[recall]] go", "repeat discards the reply" );
} );

check( "the response event carries each call's own usage, and turnUsage keeps them", function() {
	var per = [];
	var r = fake().model( "fake-chat" ).agent()
		.tool( "weather", "w", cityTool, weather )
		.on( "response", function( e ) { arrayAppend( per, e.usage.totalTokens ); } )
		.run( "[[call:weather:{""city"":""Nice""}]]" );
	eq( arrayToList( per ), "15,15", "per call" );
	eq( arrayLen( r.turnUsage ), 2, "turnUsage" );
	eq( r.turnUsage[2].inputTokens, 10, "turnUsage[2]" );
	eq( r.usage.totalTokens, 30, "the total is unchanged" );
} );

check( "turn and end hooks observe the run", function() {
	var log = [];
	fake().model( "fake-chat" ).agent()
		.tool( "weather", "w", cityTool, weather )
		.on( "turn", function( e ) { arrayAppend( log, "turn" & e.turn & ":" & arrayLen( e.toolCalls ) ); } )
		.on( "end", function( e ) { arrayAppend( log, "end:" & e.stopReason ); } )
		.run( "[[call:weather:{""city"":""Bonn""}]]" );
	eq( arrayToList( log ), "turn1:1,turn2:0,end:complete", "log" );
} );

check( "hooks can be given to one run, after the agent's own", function() {
	var log = [];
	var agent = fake().model( "fake-chat" ).agent()
		.on( "start", function( e ) { arrayAppend( log, "agent" ); } );
	agent.run( "hi", { hooks = { start = function( e ) { arrayAppend( log, "run" ); } } } );
	agent.run( "hi" );
	eq( arrayToList( log ), "agent,run,agent", "order, and only for that run" );
} );

check( "a start hook can rewrite the prompt", function() {
	var r = fake().model( "fake-chat" ).agent()
		.on( "start", function( e ) { return { input = e.input & " (rewritten)" }; } )
		.run( "plain" );
	eq( r.text, "echo: plain (rewritten)", "text" );
} );

check( "an unknown tool name can be repaired to a real tool", function() {
	var r = fake().model( "fake-chat" ).agent()
		.tool( "weather", "w", cityTool, weather )
		.on( "invalidToolCall", function( e ) { if ( e.name == "default_api" ) return { repair = "weather" }; } )
		.run( "[[call:default_api:{""city"":""Lund""}]]" );
	eq( r.text, "Results: sunny in Lund", "text" );
	eq( r.toolCalls[1].name, "weather", "recorded under the real name" );
} );

check( "a hook that throws ends the run with its own error", function() {
	var msg = raises( "hook.broke", function() {
		fake().model( "fake-chat" ).agent().on( "start", function( e ) { throw( type = "hook.broke", message = "no" ); } ).run( "x" );
	} );
	eq( msg, "no", "message" );
} );

check( "an unknown event is refused when registered", function() {
	var msg = raises( "Expression", function() { fake().model( "fake-chat" ).agent().on( "onTool", function() {} ); } );
	truthy( findNoCase( "toolCall", msg ), msg );
} );

check( "off() removes an event's hooks", function() {
	var n = 0;
	var agent = fake().model( "fake-chat" ).agent().on( "start", function( e ) { n++; } );
	agent.run( "a" );
	agent.off( "start" ).run( "b" );
	eq( n, 1, "ran once" );
} );

check( "a token budget stops before the next model call; the crossing call is the overshoot", function() {
	var r = fake().model( "fake-chat" ).agent()
		.tool( "weather", "w", cityTool, weather )
		.budget( { tokens = 20 } )
		.run( "[[loop]]" );
	eq( r.stopReason, "budget", "stopReason" );
	eq( r.turns, 2, "turns" );
	truthy( findNoCase( "30 of 20", r.stopDetail ), r.stopDetail );
} );

check( "a tool-call budget answers the extra calls instead of running them", function() {
	var ran = 0;
	var r = fake().model( "fake-chat" ).agent()
		.tool( "weather", "w", cityTool, function( city ) { ran++; return "ok"; } )
		.run( "[[call:weather:{""city"":""A""}]] [[call:weather:{""city"":""B""}]] [[call:weather:{""city"":""C""}]]", { budget = { toolCalls = 2 } } );
	eq( ran, 2, "two ran" );
	truthy( findNoCase( "budget", r.toolCalls[3].result ), r.toolCalls[3].result );
	eq( r.stopReason, "complete", "the model answered with what it had" );
} );

check( "step() drives the loop by hand: model, tools, model", function() {
	var agent = fake().model( "fake-chat" ).agent().tool( "weather", "w", cityTool, weather );
	var s1 = agent.step( "[[call:weather:{""city"":""Ghent""}]]" );
	eq( s1.step, "model", "first a model call" );
	truthy( !s1.done, "not done" );
	eq( s1.pending[1].name, "weather", "the call waits" );
	// the run state is plain data: store it, and step on from the JSON
	var s2 = agent.step( serializeJSON( s1.messages ) );
	eq( s2.step, "tools", "then the tools" );
	eq( s2.toolCalls[1].result, "sunny in Ghent", "ran" );
	var s3 = agent.step( s2.messages );
	truthy( s3.done, "done" );
	eq( s3.text, "Results: sunny in Ghent", "text" );
} );

check( "stepping stops at a gated call, and a step with a decision settles it", function() {
	var ran = [];
	var agent = fake().model( "fake-chat" ).agent()
		.tool( "weather", "w", cityTool, { handler = function( city ) { arrayAppend( ran, arguments.city ); return "ok"; }, needsApproval = true } );
	var s1 = agent.step( "[[call:weather:{""city"":""Graz""}]]" );
	var s2 = agent.step( s1.messages );
	eq( s2.stopReason, "approval", "waits" );
	eq( s2.step, "tools", "in the tools step" );
	eq( arrayLen( ran ), 0, "nothing ran" );
	var s3 = agent.step( s2.messages, { approve = [ s2.pending[1].id ] } );
	eq( arrayToList( ran ), "Graz", "approved, it ran" );
	truthy( agent.step( s3.messages ).done, "then the answer" );
} );

check( "a streamed tool call's arguments reach toolCallDelta, and run() streams for it", function() {
	var deltas = [];
	var names = [];
	var r = fake().model( "fake-chat" ).agent()
		.tool( "weather", "w", cityTool, weather )
		.on( "toolCallStart", function( e ) { arrayAppend( names, e.name ); } )
		.on( "toolCallDelta", function( e ) { arrayAppend( deltas, e.delta ); } )
		.run( "[[call:weather:{""city"":""Turin""}]]" );
	eq( arrayToList( names ), "weather", "start" );
	truthy( arrayLen( deltas ) >= 2, "fragments: #arrayLen( deltas )#" );
	eq( deserializeJSON( arrayToList( deltas, "" ) ).city, "Turin", "the fragments join to the arguments" );
	eq( r.text, "Results: sunny in Turin", "text" );
} );

check( "a toolCallDelta hook that stops cancels the run before the call runs", function() {
	var ran = 0;
	var r = fake().model( "fake-chat" ).agent()
		.tool( "weather", "w", cityTool, function( city ) { ran++; return "x"; } )
		.on( "toolCallDelta", function( e ) { return { stop = "seen enough" }; } )
		.run( "[[call:weather:{""city"":""Turin""}]]" );
	eq( r.stopReason, "stopped", "stopReason" );
	eq( r.stopDetail, "seen enough", "stopDetail" );
	eq( ran, 0, "nothing ran" );
} );

check( "an onDelta that returns false stops the stream and keeps what came", function() {
	var got = [];
	var r = fake().model( "fake-chat" ).agent().stream( "one two three four five six", function( d ) {
		arrayAppend( got, d );
		if ( arrayLen( got ) == 2 ) return false;
	} );
	eq( r.stopReason, "stopped", "stopReason" );
	// Exactly two: onDelta is not called again after it returns false, even for
	// fragments that had already arrived (the fake streams with no delay).
	eq( arrayLen( got ), 2, "deltas after stopping" );
} );

check( "reasoning deltas reach reasoningDelta", function() {
	var thought = [];
	var r = fake().model( "fake-chat" ).agent()
		.on( "reasoningDelta", function( e ) { arrayAppend( thought, e.text ); } )
		.run( "[[think]] hello" );
	eq( arrayToList( thought, "" ), "first I think", "reasoning" );
	eq( r.text, "echo: [[think]] hello", "text" );
} );

check( "describe() lists hooks and the budget; rigVersion() lists the events", function() {
	var d = fake().model( "fake-chat" ).agent().on( "toolCall", function() {} ).budget( { tokens = 5 } ).describe();
	eq( arrayToList( d.hooks ), "toolCall", "hooks" );
	eq( d.budget.tokens, 5, "budget" );
	truthy( arrayFind( rigVersion().hooks, "toolCallDelta" ), "rigVersion().hooks" );
} );

finish();
</cfscript>
