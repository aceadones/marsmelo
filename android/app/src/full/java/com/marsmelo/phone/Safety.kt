package com.marsmelo.phone

/** Where MarsMelo never acts, and which taps wait for a countdown first. */
object Safety {
    private val BLOCKED = mapOf(
        "com.android.packageinstaller" to "the app installer",
        "com.google.android.packageinstaller" to "the app installer",
        "com.android.permissioncontroller" to "a permission screen",
        "com.google.android.permissioncontroller" to "a permission screen",
    )

    /** Why the agent must stop here, or null when it may act. */
    fun blocked(pkg: String?, locked: Boolean, ownPkg: String): String? = when {
        locked -> "The phone is locked."
        pkg != null && pkg in BLOCKED -> "This is ${BLOCKED[pkg]}; that is yours to tap."
        pkg == ownPkg -> null
        else -> null
    }

    private val RISKY = listOf(
        "send" to "Sending", "delete" to "Deleting", "remove" to "Removing", "pay" to "Paying", "buy" to "Buying",
        "purchase" to "Buying", "place order" to "Ordering", "checkout" to "Checking out", "check out" to "Checking out",
        "transfer" to "Transferring", "post" to "Posting", "publish" to "Publishing", "uninstall" to "Uninstalling",
        "erase" to "Erasing", "factory reset" to "Resetting", "reset" to "Resetting", "sign out" to "Signing out",
        "log out" to "Logging out", "subscribe" to "Subscribing", "book" to "Booking", "confirm" to "Confirming",
    )

    /** "All" that lands on "Delete all": the countdown was decided on the asked name, so nobody was asked. */
    fun saysMore(label: String, asked: String) = risky(label) != null && risky(asked) == null

    /** The countdown word for a tap that is hard to undo ("Sending"), or null. */
    fun risky(label: String): String? {
        val l = " " + label.lowercase().replace(Regex("[^a-z ]"), " ").replace(Regex("\\s+"), " ").trim() + " "
        if (l.length > 40) return null // long labels are text, not buttons
        return RISKY.firstOrNull { (w, _) -> l.contains(" $w ") }?.second
    }
}
