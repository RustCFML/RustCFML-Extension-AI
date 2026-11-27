<cfscript>
request.reqId = createUUID();
r = application.agent.run( "[[call:weather:{""city"":""#url.city#""}]]" );
expected = "Results: kept:#url.city#@#request.reqId#";
writeOutput( ( r.text == expected ? "PASS" : "FAIL got [#r.text#] want [#expected#]" ) & " hits=" & application.hits );
</cfscript>
