/**
 * Calls a tool on behalf of the rig extension, inside try/catch.
 *
 * This has to be CFML. When CFML that an extension called throws, the engine
 * raises that error as soon as the extension call returns, even if the
 * extension handled it. A tool that throws must reach the model as a tool
 * error, not end the run, so the exception is caught on this side of the
 * boundary and handed back as data.
 *
 * Arguments go in by name (argumentCollection), so a tool written as
 * `function( city, days )` gets the model's `{ "city": ..., "days": ... }`.
 */
component {

	public struct function callFn( required any fn, struct args = {} ) {
		try {
			var value = arguments.fn( argumentCollection = arguments.args );
			if ( isNull( value ) ) {
				return { ok = true };
			}
			return { ok = true, value = value };
		} catch ( any e ) {
			return { ok = false, message = e.message, type = e.type, detail = e.detail ?: "" };
		}
	}

	public struct function callMethod( required any target, required string method, struct args = {} ) {
		try {
			var value = invoke( arguments.target, arguments.method, arguments.args );
			if ( isNull( value ) ) {
				return { ok = true };
			}
			return { ok = true, value = value };
		} catch ( any e ) {
			return { ok = false, message = e.message, type = e.type, detail = e.detail ?: "" };
		}
	}

}
