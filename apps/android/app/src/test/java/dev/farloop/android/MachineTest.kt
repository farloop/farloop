package dev.farloop.android

import java.io.File
import javax.xml.parsers.DocumentBuilderFactory
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.farloop_ffi.Outcome

/**
 * The question "add this machine?": what the computer's last word means on this phone,
 * and the words the screen then shows. The words are checked as they stand in strings.xml,
 * against the ones agreed for both phone apps.
 */
class MachineTest {
    /**
     * strings.xml as the app reads it: its escapes resolved, its marks for names left out.
     * A non-breaking space is a space here: it changes where a line may end, not the words.
     */
    private val strings: Map<String, String> by lazy {
        val file = File("src/main/res/values/strings.xml")
        val nodes = DocumentBuilderFactory.newInstance().newDocumentBuilder().parse(file).getElementsByTagName("string")
        (0 until nodes.length).associate { index ->
            val node = nodes.item(index)
            node.attributes.getNamedItem("name").nodeValue to node.textContent.replace("\\'", "'").replace("\\u00A0", " ").replace("*", "")
        }
    }

    /** The resource of this number, by the name it has in `R.string`. */
    private fun text(id: Int, vararg names: String): String {
        val name = R.string::class.java.fields.first { it.getInt(null) == id }.name
        return String.format(strings.getValue(name), *names)
    }

    private fun ending(kind: MachineEndKind, detail: String = "") = MachineEnding(computer = "studio-mac", name = "build-box", kind = kind, detail = detail)

    /** The headline and the sentence under it, as the result screen puts them together. */
    private fun shown(ending: MachineEnding): Pair<String, String?> {
        val words = ending.words()
        return text(words.title) to (words.text?.let { text(it, words.names) } ?: words.said)
    }

    @Test
    fun theComputersLastWordSaysHowTheQuestionEnded() {
        assertEquals(MachineEndKind.Added, machineEndKind(Outcome.ACCEPTED, added = true))
        assertEquals(MachineEndKind.Expired, machineEndKind(Outcome.EXPIRED, added = false))
        assertEquals(MachineEndKind.Cancelled, machineEndKind(Outcome.LISTENER_GONE, added = false))
        assertEquals(MachineEndKind.NotAdded, machineEndKind(Outcome.FAILED, added = true))
        assertEquals(MachineEndKind.NotAdded, machineEndKind(Outcome.DENIED, added = false))
        assertEquals(MachineEndKind.NotAdded, machineEndKind(Outcome.REJECTED, added = false))
    }

    @Test
    fun aMachineIsOnlyCalledAddedAfterTheTapOnAdd() {
        // A computer that says "accepted" to a question nobody answered has added nothing.
        assertEquals(MachineEndKind.NotAdded, machineEndKind(Outcome.ACCEPTED, added = false))
        // And one that ran out or was taken back after the tap was not added either.
        for (result in Outcome.entries) {
            if (result != Outcome.ACCEPTED) assertNotEquals(result.name, MachineEndKind.Added, machineEndKind(result, added = true))
        }
    }

    @Test
    fun theQuestionIsAskedInTheAgreedWords() {
        assertEquals("Add build-box?", String.format(strings.getValue("machine_title"), "build-box"))
        assertEquals(
            "studio-mac asks to add machines under this name. They will send their sign-ins to this phone, like a computer you paired.",
            String.format(strings.getValue("machine_text"), "studio-mac"),
        )
        assertEquals("Agree only if you are setting them up yourself, right now.", strings["machine_caution"])
        assertEquals("Add", strings["machine_add"])
        assertEquals("Don't add", strings["machine_dont_add"])
        assertEquals("Adding…", strings["machine_adding"])
        assertEquals("Added by studio-mac", String.format(strings.getValue("added_by"), "studio-mac"))
    }

    @Test
    fun anAddedMachineIsNamed() {
        assertEquals("Added." to "build-box can now ask this phone to sign in.", shown(ending(MachineEndKind.Added, "the machine was added")))
    }

    @Test
    fun aQuestionThatRanOutOrWasTakenBackNamesTheComputer() {
        // The computer's own words for these are not shown: the app's say where to start again.
        assertEquals(
            "Too late." to "The request ran out. Start again on studio-mac.",
            shown(ending(MachineEndKind.Expired, "the phone did not answer in time. Open Farloop on the phone and try again")),
        )
        assertEquals("Cancelled." to "It was cancelled on studio-mac.", shown(ending(MachineEndKind.Cancelled, "it was cancelled on the computer")))
    }

    @Test
    fun anythingElseIsNotAddedInTheComputersWords() {
        assertEquals("Not added." to "no key could be made", shown(ending(MachineEndKind.NotAdded, " no key could be made ")))
        // With nothing said there is only the headline.
        assertEquals("Not added.", shown(ending(MachineEndKind.NotAdded, "  ")).first)
        assertNull(shown(ending(MachineEndKind.NotAdded, "  ")).second)
    }

    @Test
    fun everyOutcomeHasItsWords() {
        val expected = mapOf(
            Outcome.ACCEPTED to "Added.",
            Outcome.EXPIRED to "Too late.",
            Outcome.LISTENER_GONE to "Cancelled.",
            Outcome.FAILED to "Not added.",
            Outcome.DENIED to "Not added.",
            Outcome.REJECTED to "Not added.",
        )
        for (result in Outcome.entries) {
            assertEquals(expected.getValue(result), shown(ending(machineEndKind(result, added = true), "why")).first)
        }
    }
}
