package app.lifelink.ui

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.lifelink.Core
import app.lifelink.R

@Composable
fun ChatScreen() {
    val ui by Core.ui.collectAsState()
    val context = LocalContext.current
    val clipboard = LocalClipboardManager.current
    var selected by remember { mutableStateOf<String?>(null) }
    var draft by remember { mutableStateOf("") }
    var adding by remember { mutableStateOf(false) }
    val peer = selected ?: ui.contacts.keys.firstOrNull()

    Column(Modifier.fillMaxSize().background(MidnightBlack).imePadding()) {
        // Header: wordmark, how many phones are in range, Crowd Mode level.
        Row(
            Modifier.fillMaxWidth().padding(16.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Image(painterResource(R.drawable.lifelink_wordmark), "LIFELINK", Modifier.height(28.dp))
            Column(horizontalAlignment = Alignment.End) {
                Text("${ui.peersNearby} nearby", color = FrostWhite, fontSize = 13.sp)
                Text(ui.crowd, color = SoftRose, fontSize = 11.sp)
            }
        }
        Row(Modifier.padding(horizontal = 12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            TextButton(onClick = { clipboard.setText(AnnotatedString(ui.myCard)) }) { Text("Copy my card") }
            TextButton(onClick = { adding = true }) { Text("Add contact") }
        }
        LazyRow(Modifier.padding(horizontal = 12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            items(ui.contacts.entries.toList()) { (id, name) ->
                FilterChip(selected = id == peer, onClick = { selected = id }, label = { Text(name) })
            }
        }
        LazyColumn(Modifier.weight(1f).fillMaxWidth().padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            items(ui.lines.filter { it.peer == peer }) { line -> Bubble(line.text, line.mine, line.state, line.hops) }
        }
        Row(Modifier.fillMaxWidth().padding(12.dp), verticalAlignment = Alignment.CenterVertically) {
            OutlinedTextField(
                value = draft,
                onValueChange = { draft = it },
                modifier = Modifier.weight(1f),
                placeholder = { Text("Message (works without signal)") },
            )
            Spacer(Modifier.size(8.dp))
            Box(Modifier.clip(RoundedCornerShape(50)).background(BrandGradient)) {
                Button(
                    onClick = { if (peer != null && draft.isNotBlank()) { Core.send(peer, draft); draft = "" } },
                    enabled = peer != null,
                    colors = androidx.compose.material3.ButtonDefaults.buttonColors(containerColor = androidx.compose.ui.graphics.Color.Transparent),
                ) { Text("Send", color = FrostWhite) }
            }
        }
    }

    if (adding) {
        var card by remember { mutableStateOf("") }
        var error by remember { mutableStateOf<String?>(null) }
        AlertDialog(
            onDismissRequest = { adding = false },
            title = { Text("Add contact") },
            text = {
                Column {
                    Text("Paste the card your friend copied (QR scanning comes next).")
                    OutlinedTextField(card, { card = it }, Modifier.fillMaxWidth())
                    error?.let { Text(it, color = ElectricRaspberry) }
                }
            },
            confirmButton = {
                TextButton(onClick = {
                    Core.addContact(context, card)
                        .onSuccess { selected = it; adding = false }
                        .onFailure { error = "That card isn't valid" }
                }) { Text("Add") }
            },
            dismissButton = { TextButton(onClick = { adding = false }) { Text("Cancel") } },
        )
    }
}

@Composable
private fun Bubble(text: String, mine: Boolean, state: String, hops: Int) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = if (mine) Arrangement.End else Arrangement.Start) {
        Column(
            Modifier
                .widthIn(max = 300.dp)
                .clip(RoundedCornerShape(18.dp))
                .background(if (mine) BrandGradient else androidx.compose.ui.graphics.SolidColor(androidx.compose.ui.graphics.Color(0xFF1C1C2E)))
                .padding(horizontal = 14.dp, vertical = 9.dp),
        ) {
            Text(text, color = FrostWhite)
            val meta = if (mine) state else if (hops > 1) "via $hops hops" else ""
            if (meta.isNotEmpty()) Text(meta, color = SoftRose, fontSize = 11.sp)
        }
    }
}
