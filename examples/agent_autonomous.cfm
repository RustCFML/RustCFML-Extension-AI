<cfscript>
/**
 * An extractor that feeds its own output back in, counting up until it
 * passes 2000.
 * Mirrors Rig's examples/agent_autonomous. Rig loops until the number is
 * reached; this also stops after 200 steps, in case a model never adds.
 */
include "_provider.cfm";

counter = {
	type = "object",
	properties = { number = { type = "integer", description = "The latest counter value produced by the extractor." } },
	required = [ "number" ]
};
step = extractor( counter, "Add a random whole number between 1 and 64 to the number you receive. Return only the updated number." );

current = 0;
for ( i = 1; i <= 200 && current < 2000; i++ ) {
	next = step.run( toString( current ) ).output.number;
	say( "Step #i#: #current# -> #next#" );
	current = next;
	if ( current < 2000 ) {
		pause( 1000 );
	}
}
say( "Finished with number: " & current );
</cfscript>
