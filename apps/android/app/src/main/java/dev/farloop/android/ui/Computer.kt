package dev.farloop.android.ui

import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.farloop.android.PairedComputer
import dev.farloop.android.R

/** One computer: the loop to it, how this phone reaches it, and the way to forget it. */
@Composable
internal fun ComputerScreen(computer: PairedComputer, nav: Nav, actions: Actions) {
    var forgetting by remember { mutableStateOf(false) }
    val standing = computer.standing
    BackGesture(onBack = nav.back) {
        ScreenFrame {
            RoundButton(Glyph.Back, stringResource(R.string.back), nav.back)
            Spacer(Modifier.height(26.dp))
            Swap(computer.name) { name -> FittedDisplay(name, NameFits, Modifier.semantics { heading() }) }
            Spacer(Modifier.height(26.dp))
            LoopTrack(
                standing.track,
                spoken = stringResource(
                    when (standing) {
                        Standing.InReach -> R.string.track_idle
                        Standing.Connecting -> R.string.track_connecting
                        Standing.OutOfReach -> R.string.track_broken
                    },
                    computer.name,
                ),
                left = TrackEnd(computer.name, computer.way()),
                right = TrackEnd(
                    stringResource(R.string.this_phone),
                    stringResource(
                        when (standing) {
                            Standing.InReach -> R.string.in_reach
                            Standing.Connecting -> R.string.connecting
                            Standing.OutOfReach -> R.string.out_of_reach
                        }
                    ),
                    warn = standing == Standing.OutOfReach,
                ),
            )
            Spacer(Modifier.height(14.dp))
            Card {
                Fact(
                    stringResource(R.string.connection),
                    stringResource(if (computer.hosted) R.string.connection_tunnel else R.string.connection_relay),
                )
                Hairline()
                Fact(stringResource(R.string.address), computer.address, monospaced = true)
            }
            if (computer.hosted) {
                // No relay with push credentials is involved, and the tunnel's address can change.
                Text(
                    stringResource(R.string.tunnel_note),
                    style = Type.body,
                    color = palette.ink2,
                    modifier = Modifier.padding(start = 4.dp, end = 4.dp, top = 16.dp, bottom = 14.dp),
                )
                TonalButton(stringResource(R.string.scan_a_new_code), nav.scan)
                Spacer(Modifier.height(6.dp))
            } else {
                Spacer(Modifier.height(16.dp))
            }
            // Removing something is said in red text, never as a filled red button.
            PlainButton(stringResource(R.string.forget_this_computer), onClick = { forgetting = true }, Modifier.fillMaxWidth(), color = palette.red)
        }
    }

    if (forgetting) {
        AlertDialog(
            onDismissRequest = { forgetting = false },
            shape = RoundedCornerShape(28.dp),
            containerColor = palette.raised,
            titleContentColor = palette.ink,
            textContentColor = palette.ink2,
            title = { Text(stringResource(R.string.forget_title, computer.name), style = TextStyle(fontSize = 20.sp, lineHeight = 26.sp, fontWeight = FontWeight.SemiBold)) },
            text = { RichText(pieces(stringResource(R.string.forget_text)), style = Type.body, color = palette.ink2) },
            confirmButton = {
                PlainButton(
                    stringResource(R.string.forget),
                    onClick = {
                        forgetting = false
                        actions.forget(computer.id)
                    },
                    color = palette.red,
                )
            },
            dismissButton = { PlainButton(stringResource(R.string.cancel), onClick = { forgetting = false }) },
        )
    }
}

/** One row of the detail card: what it is, small, over what it says. */
@Composable
private fun Fact(label: String, value: String, monospaced: Boolean = false) {
    CardRow(Modifier.semantics(mergeDescendants = true) {}) {
        Text(label, style = Type.rowDetail, color = palette.ink2)
        if (monospaced) {
            Spacer(Modifier.height(4.dp))
            // A long address goes on to the next line after a dot or a hyphen, not inside a word.
            Text(
                value.replace(".", ".\u200B").replace("-", "-\u200B"),
                style = Type.code.copy(fontSize = 15.sp, lineHeight = 20.sp),
                color = palette.ink,
                modifier = Modifier.clearAndSetSemantics { contentDescription = value },
            )
        } else {
            Spacer(Modifier.height(3.dp))
            Text(value, style = Type.rowTitle.copy(fontWeight = FontWeight.Medium), color = palette.ink)
        }
    }
}
