/**
 * The arithmetic tools several of Rig's examples define (add, subtract,
 * multiply, divide), as one component: every function marked `tool` becomes
 * a tool, its doc comment the description and its @-lines the arguments'.
 * Rig's take whole numbers (i32), so these do too, and divide truncates.
 */
component {

	/**
	 * Add x and y together
	 * @x The first number to add
	 * @y The second number to add
	 */
	public numeric function add( required numeric x, required numeric y ) tool=true {
		return int( arguments.x ) + int( arguments.y );
	}

	/**
	 * Subtract y from x (i.e.: x - y)
	 * @x The number to subtract from
	 * @y The number to subtract
	 */
	public numeric function subtract( required numeric x, required numeric y ) tool=true {
		return int( arguments.x ) - int( arguments.y );
	}

	/**
	 * Compute the product of x and y (i.e.: x * y)
	 * @x The first factor in the product
	 * @y The second factor in the product
	 */
	public numeric function multiply( required numeric x, required numeric y ) tool=true {
		return int( arguments.x ) * int( arguments.y );
	}

	/**
	 * Compute the Quotient of x and y (i.e.: x / y). Useful for ratios.
	 * @x The Dividend of the division. The number being divided
	 * @y The Divisor of the division. The number by which the dividend is being divided
	 */
	public numeric function divide( required numeric x, required numeric y ) tool=true {
		if ( int( arguments.y ) == 0 ) {
			throw( type = "math", message = "division by zero" );
		}
		return fix( int( arguments.x ) / int( arguments.y ) );
	}

}
