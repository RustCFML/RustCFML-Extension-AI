component hint="Tools for the tests" {

	variables.calls = 0;

	/**
	 * Current weather for a city.
	 * @city The city name
	 */
	public string function weather( required string city ) tool=true {
		variables.calls++;
		return "sunny in " & arguments.city;
	}

	public numeric function add( required numeric a, required numeric b ) tool="Add two numbers" {
		variables.calls++;
		return arguments.a + arguments.b;
	}

	public string function broken() tool="Always fails" {
		throw( message = "the component tool broke", type = "tools.broken" );
	}

	public numeric function callCount() {
		return variables.calls;
	}

}
