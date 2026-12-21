
package app.lifelink.ui

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.lifelink.Core
import app.lifelink.R

@Composable
fun ChatScreen() {
    val ui by Core.ui.collectAsState()
    val context = LocalContext.current
    val clipboard = LocalClipboardManager.current

    var selectedPeer by remember { mutableStateOf<String?>(null) }
    var showAddContact by remember { mutableStateOf(false) }
    var showProfile by remember { mutableStateOf(false) }
    var showSettings by remember { mutableStateOf(false) }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(MidnightBlack)
            .statusBarsPadding()
            .imePadding()
    ) {
        LifelinkHeader(
            username = ui.myName,
            nearbyCount = ui.peersNearby,
            onProfileClick = { showProfile = true },
            onSettingsClick = { showSettings = true }
        )

        when {
            !ui.profileReady -> {
                UsernameSetupScreen()
            }

            showSettings -> {
                SettingsScreen(
                    username = ui.myName,
                    onBack = { showSettings = false },
                    onProfileClick = { showProfile = true }
                )
            }

            selectedPeer != null -> {
                val peerName = ui.contacts[selectedPeer] ?: "Friend"

                ChatView(
                    peerId = selectedPeer!!,
                    peerName = peerName,
                    messages = ui.lines.filter { it.peer == selectedPeer },
                    nearbyCount = ui.peersNearby,
                    onBack = { selectedPeer = null }
                )
            }

            else -> {
                HomeScreen(
                    contacts = ui.contacts,
                    messages = ui.lines,
                    nearbyCount = ui.peersNearby,
                    crowd = ui.crowd,
                    onContactClick = { selectedPeer = it },
                    onAddContact = { showAddContact = true }
                )
            }
        }
    }

    if (showAddContact) {
        AddContactDialog(
            onDismiss = { showAddContact = false },
            onAdd = { card ->
                Core.addContact(context, card)
                    .onSuccess { id ->
                        selectedPeer = id
                        showAddContact = false
                    }
            }
        )
    }

    if (showProfile) {
        ProfileDialog(
            username = ui.myName,
            card = ui.myCard,
            onCopyCard = {
                clipboard.setText(AnnotatedString(ui.myCard))
                showProfile = false
            },
            onDismiss = { showProfile = false }
        )
    }
}

// ------------------------------------------------------------
// PERMANENT BRAND HEADER
// ------------------------------------------------------------

@Composable
private fun LifelinkHeader(
    username: String,
    nearbyCount: Int,
    onProfileClick: () -> Unit,
    onSettingsClick: () -> Unit
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .background(
                Brush.horizontalGradient(
                    listOf(
                        Color(0xFF111020),
                        Color(0xFF1B1028),
                        Color(0xFF111020)
                    )
                )
            )
            .padding(horizontal = 18.dp, vertical = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween
    ) {
        Image(
            painter = painterResource(R.drawable.lifelink_wordmark),
            contentDescription = "LIFELINK",
            modifier = Modifier.height(40.dp)
        )

        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(11.dp)
        ) {
            Column(horizontalAlignment = Alignment.End) {
                Text(
                    text = "$nearbyCount connected",
                    color = FrostWhite,
                    fontSize = 11.sp,
                    fontWeight = FontWeight.Medium
                )
                Text(
                    text = "MESH NETWORK",
                    color = SoftRose,
                    fontSize = 9.sp,
                    letterSpacing = 1.sp
                )
            }

            Box(
                modifier = Modifier
                    .size(36.dp)
                    .clip(CircleShape)
                    .background(SurfaceElevated)
                    .clickable(onClick = onSettingsClick),
                contentAlignment = Alignment.Center
            ) {
                Text("⚙", color = FrostWhite, fontSize = 20.sp)
            }

            Box(
                modifier = Modifier
                    .size(42.dp)
                    .clip(CircleShape)
                    .background(BrandGradient)
                    .clickable(onClick = onProfileClick),
                contentAlignment = Alignment.Center
            ) {
                Text(
                    text = username.firstOrNull()?.uppercase() ?: "?",
                    color = FrostWhite,
                    fontSize = 18.sp,
                    fontWeight = FontWeight.Bold
                )
            }
        }
    }
}

// ------------------------------------------------------------
// FIRST-LAUNCH USERNAME SETUP
// ------------------------------------------------------------

@Composable
private fun UsernameSetupScreen() {
    val context = LocalContext.current

    var username by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .padding(24.dp),
        contentAlignment = Alignment.Center
    ) {
        Column(
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(16.dp)
        ) {
            Box(
                modifier = Modifier
                    .size(76.dp)
                    .clip(RoundedCornerShape(24.dp))
                    .background(BrandGradient),
                contentAlignment = Alignment.Center
            ) {
                Text(
                    "L",
                    color = FrostWhite,
                    fontSize = 38.sp,
                    fontWeight = FontWeight.Bold
                )
            }

            Text(
                "Welcome to LIFELINK",
                color = FrostWhite,
                fontSize = 25.sp,
                fontWeight = FontWeight.Bold
            )

            Text(
                "Your identity. Your network. Your connection.",
                color = MutedText,
                fontSize = 13.sp
            )

            Spacer(Modifier.height(8.dp))

            OutlinedTextField(
                value = username,
                onValueChange = {
                    username = it
                    error = null
                },
                modifier = Modifier.fillMaxWidth(),
                singleLine = true,
                label = { Text("Choose a username") },
                placeholder = { Text("Your name") }
            )

            Text(
                "Use 2–24 characters.",
                color = MutedText,
                fontSize = 11.sp
            )

            error?.let {
                Text(it, color = ElectricRaspberry, fontSize = 12.sp)
            }

            Button(
                onClick = {
                    Core.setUsername(context, username)
                        .onFailure {
                            error = it.message ?: "Could not save username."
                        }
                },
                enabled = username.trim().length in 2..24,
                modifier = Modifier.fillMaxWidth(),
                colors = ButtonDefaults.buttonColors(
                    containerColor = ElectricRaspberry
                )
            ) {
                Text("Continue")
            }
        }
    }
}

// ------------------------------------------------------------
// HOME / CONTACT LIST
// ------------------------------------------------------------

@Composable
private fun HomeScreen(
    contacts: Map<String, String>,
    messages: List<app.lifelink.ChatLine>,
    nearbyCount: Int,
    crowd: String,
    onContactClick: (String) -> Unit,
    onAddContact: () -> Unit
) {
    Column(
        modifier = Modifier
            .fillMaxSize()
            .padding(horizontal = 18.dp)
    ) {
        Spacer(Modifier.height(22.dp))

        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween
        ) {
            Column {
                Text(
                    "Messages",
                    color = FrostWhite,
                    fontSize = 26.sp,
                    fontWeight = FontWeight.Bold
                )
                Text(
                    "Your people, one connection away.",
                    color = MutedText,
                    fontSize = 12.sp
                )
            }

            Button(
                onClick = onAddContact,
                colors = ButtonDefaults.buttonColors(
                    containerColor = ElectricRaspberry
                ),
                shape = RoundedCornerShape(14.dp)
            ) {
                Text("+ Add")
            }
        }

        Spacer(Modifier.height(18.dp))

        ConnectionBanner(nearbyCount = nearbyCount, crowd = crowd)

        Spacer(Modifier.height(20.dp))

        Text(
            "YOUR CONTACTS",
            color = SoftRose,
            fontSize = 11.sp,
            fontWeight = FontWeight.Bold,
            letterSpacing = 1.5.sp
        )

        Spacer(Modifier.height(10.dp))

        if (contacts.isEmpty()) {
            Box(
                modifier = Modifier
                    .weight(1f)
                    .fillMaxWidth(),
                contentAlignment = Alignment.Center
            ) {
                Column(
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(10.dp)
                ) {
                    Text("✦", color = ElectricRaspberry, fontSize = 42.sp)
                    Text(
                        "Your galaxy starts here.",
                        color = FrostWhite,
                        fontSize = 18.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                    Text(
                        "Add a contact to begin your first conversation.",
                        color = MutedText,
                        fontSize = 12.sp
                    )
                    TextButton(onClick = onAddContact) {
                        Text("Add your first contact")
                    }
                }
            }
        } else {
            LazyColumn(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(9.dp)
            ) {
                items(
                    items = contacts.entries.toList(),
                    key = { it.key }
                ) { entry ->
                    val peerId = entry.key
                    val name = entry.value

                    val lastMessage = messages.lastOrNull {
                        it.peer == peerId
                    }

                    val preview = when {
                        lastMessage == null -> "Start a conversation"
                        lastMessage.mine -> "You: ${lastMessage.text}"
                        else -> lastMessage.text
                    }

                    ContactCard(
                        name = name,
                        preview = preview,
                        onClick = { onContactClick(peerId) }
                    )
                }

                item { Spacer(Modifier.height(18.dp)) }
            }
        }
    }
}

// ------------------------------------------------------------
// CONTACT CARD
// ------------------------------------------------------------

@Composable
private fun ContactCard(
    name: String,
    preview: String,
    onClick: () -> Unit
) {
    Card(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onClick),
        shape = RoundedCornerShape(18.dp),
        colors = CardDefaults.cardColors(containerColor = SurfaceDark)
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 14.dp, vertical = 15.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Box(
                modifier = Modifier
                    .size(49.dp)
                    .clip(CircleShape)
                    .background(BrandGradient),
                contentAlignment = Alignment.Center
            ) {
                Text(
                    name.firstOrNull()?.uppercase() ?: "?",
                    color = FrostWhite,
                    fontSize = 20.sp,
                    fontWeight = FontWeight.Bold
                )
            }

            Spacer(Modifier.width(13.dp))

            Column(modifier = Modifier.weight(1f)) {
                Text(
                    name,
                    color = FrostWhite,
                    fontSize = 15.sp,
                    fontWeight = FontWeight.SemiBold
                )

                Spacer(Modifier.height(4.dp))

                Text(
                    preview,
                    color = MutedText,
                    fontSize = 12.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }

            Text("›", color = SoftRose, fontSize = 28.sp)
        }
    }
}

// ------------------------------------------------------------
// CHAT SCREEN
// ------------------------------------------------------------

@Composable
private fun ChatView(
    peerId: String,
    peerName: String,
    messages: List<app.lifelink.ChatLine>,
    nearbyCount: Int,
    onBack: () -> Unit
) {
    var draft by remember(peerId) { mutableStateOf("") }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .padding(horizontal = 14.dp)
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(vertical = 13.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text(
                "‹",
                color = SoftRose,
                fontSize = 34.sp,
                modifier = Modifier.clickable(onClick = onBack)
            )

            Spacer(Modifier.width(12.dp))

            Box(
                modifier = Modifier
                    .size(42.dp)
                    .clip(CircleShape)
                    .background(BrandGradient),
                contentAlignment = Alignment.Center
            ) {
                Text(
                    peerName.firstOrNull()?.uppercase() ?: "?",
                    color = FrostWhite,
                    fontWeight = FontWeight.Bold,
                    fontSize = 17.sp
                )
            }

            Spacer(Modifier.width(11.dp))

            Column {
                Text(
                    peerName,
                    color = FrostWhite,
                    fontSize = 16.sp,
                    fontWeight = FontWeight.SemiBold
                )
                Text(
                    "LIFELINK CONTACT",
                    color = SoftRose,
                    fontSize = 9.sp,
                    letterSpacing = 1.sp
                )
            }
        }

        ConnectionBanner(nearbyCount = nearbyCount, crowd = null)

        Spacer(Modifier.height(10.dp))

        if (messages.isEmpty()) {
            Box(
                modifier = Modifier
                    .weight(1f)
                    .fillMaxWidth(),
                contentAlignment = Alignment.Center
            ) {
                Column(horizontalAlignment = Alignment.CenterHorizontally) {
                    Text("✦", color = ElectricRaspberry, fontSize = 34.sp)
                    Text(
                        "A new conversation",
                        color = FrostWhite,
                        fontSize = 17.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                    Text(
                        "Send the first message to $peerName.",
                        color = MutedText,
                        fontSize = 12.sp
                    )
                }
            }
        } else {
            LazyColumn(
                modifier = Modifier
                    .weight(1f)
                    .fillMaxWidth(),
                verticalArrangement = Arrangement.spacedBy(9.dp)
            ) {
                items(messages, key = { it.id }) { line ->
                    MessageBubble(
                        text = line.text,
                        mine = line.mine,
                        state = line.state,
                        hops = line.hops
                    )
                }

                item { Spacer(Modifier.height(8.dp)) }
            }
        }

        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(vertical = 12.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            OutlinedTextField(
                value = draft,
                onValueChange = { draft = it },
                modifier = Modifier.weight(1f),
                placeholder = { Text("Write a message...") },
                shape = RoundedCornerShape(22.dp),
                maxLines = 4
            )

            Spacer(Modifier.width(8.dp))

            Button(
                onClick = {
                    if (draft.isNotBlank()) {
                        Core.send(peerId, draft.trim())
                        draft = ""
                    }
                },
                enabled = draft.isNotBlank(),
                shape = CircleShape,
                modifier = Modifier.size(50.dp),
                contentPadding = PaddingValues(0.dp),
                colors = ButtonDefaults.buttonColors(
                    containerColor = ElectricRaspberry
                )
            ) {
                Text("➤", color = FrostWhite, fontSize = 19.sp)
            }
        }
    }
}

// ------------------------------------------------------------
// MESSAGE BUBBLE
// ------------------------------------------------------------

@Composable
private fun MessageBubble(
    text: String,
    mine: Boolean,
    state: String,
    hops: Int
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = if (mine) Arrangement.End else Arrangement.Start
    ) {
        Column(
            modifier = Modifier
                .clip(RoundedCornerShape(18.dp))
                .background(
                    if (mine) BrandGradient
                    else Brush.linearGradient(
                        listOf(Color(0xFF29283B), Color(0xFF1C1B2D))
                    )
                )
                .padding(horizontal = 14.dp, vertical = 10.dp)
        ) {
            Text(text, color = FrostWhite, fontSize = 14.sp)

            val metadata = if (mine) {
                state
            } else if (hops > 1) {
                "Via $hops hops"
            } else {
                ""
            }

            if (metadata.isNotBlank()) {
                Spacer(Modifier.height(4.dp))
                Text(metadata, color = SoftRose, fontSize = 10.sp)
            }
        }
    }
}

// ------------------------------------------------------------
// CONNECTION STATUS
// ------------------------------------------------------------

@Composable
private fun ConnectionBanner(
    nearbyCount: Int,
    crowd: String?
) {
    Card(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(15.dp),
        colors = CardDefaults.cardColors(
            containerColor = Color(0xFF1B1729)
        )
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 14.dp, vertical = 11.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Box(
                modifier = Modifier
                    .size(9.dp)
                    .clip(CircleShape)
                    .background(
                        if (nearbyCount > 0) Color(0xFF63D9A2)
                        else ElectricRaspberry
                    )
            )

            Spacer(Modifier.width(10.dp))

            Column(modifier = Modifier.weight(1f)) {
                Text(
                    if (nearbyCount > 0) "Mesh connections active"
                    else "Waiting for nearby devices",
                    color = FrostWhite,
                    fontSize = 12.sp,
                    fontWeight = FontWeight.Medium
                )

                Text(
                    "Nearby connections: $nearbyCount",
                    color = MutedText,
                    fontSize = 10.sp
                )
            }

            crowd?.let {
                Text(
                    it.uppercase(),
                    color = SoftRose,
                    fontSize = 9.sp,
                    letterSpacing = 1.sp
                )
            }
        }
    }
}

// ------------------------------------------------------------
// PROFILE DIALOG
// ------------------------------------------------------------

@Composable
private fun ProfileDialog(
    username: String,
    card: String,
    onCopyCard: () -> Unit,
    onDismiss: () -> Unit
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Your profile") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(
                    username,
                    color = ElectricRaspberry,
                    fontSize = 20.sp,
                    fontWeight = FontWeight.Bold
                )

                Text(
                    "Your LIFELINK identity card lets other people add you.",
                    color = MutedText,
                    fontSize = 12.sp
                )
            }
        },
        confirmButton = {
            TextButton(onClick = onCopyCard) {
                Text("Copy my contact card")
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text("Close")
            }
        }
    )
}

// ------------------------------------------------------------
// ADD CONTACT DIALOG
// ------------------------------------------------------------

@Composable
private fun AddContactDialog(
    onDismiss: () -> Unit,
    onAdd: (String) -> Unit
) {
    var card by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Add a contact") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(
                    "Paste the contact card shared by your friend.",
                    color = MutedText,
                    fontSize = 12.sp
                )

                OutlinedTextField(
                    value = card,
                    onValueChange = {
                        card = it
                        error = null
                    },
                    modifier = Modifier.fillMaxWidth(),
                    placeholder = { Text("Paste contact card") },
                    minLines = 3,
                    maxLines = 5
                )

                error?.let {
                    Text(it, color = ElectricRaspberry, fontSize = 11.sp)
                }
            }
        },
        confirmButton = {
            TextButton(
                onClick = {
                    if (card.isBlank()) {
                        error = "Please paste a contact card."
                    } else {
                        onAdd(card)
                    }
                }
            ) {
                Text("Add contact")
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text("Cancel")
            }
        }
    )
}

// ------------------------------------------------------------
// SETTINGS SCREEN
// ------------------------------------------------------------

@Composable
private fun SettingsScreen(
    username: String,
    onBack: () -> Unit,
    onProfileClick: () -> Unit
) {
    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(MidnightBlack)
            .padding(horizontal = 18.dp)
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(vertical = 22.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text(
                "‹",
                color = SoftRose,
                fontSize = 34.sp,
                modifier = Modifier.clickable(onClick = onBack)
            )

            Spacer(Modifier.width(14.dp))

            Column {
                Text(
                    "Settings",
                    color = FrostWhite,
                    fontSize = 25.sp,
                    fontWeight = FontWeight.Bold
                )
                Text(
                    "Make LIFELINK yours.",
                    color = MutedText,
                    fontSize = 12.sp
                )
            }
        }

        Text(
            "ACCOUNT",
            color = SoftRose,
            fontSize = 11.sp,
            fontWeight = FontWeight.Bold,
            letterSpacing = 1.5.sp
        )

        Spacer(Modifier.height(10.dp))

        Card(
            modifier = Modifier
                .fillMaxWidth()
                .clickable(onClick = onProfileClick),
            shape = RoundedCornerShape(18.dp),
            colors = CardDefaults.cardColors(containerColor = SurfaceDark)
        ) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(17.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Box(
                    modifier = Modifier
                        .size(50.dp)
                        .clip(CircleShape)
                        .background(BrandGradient),
                    contentAlignment = Alignment.Center
                ) {
                    Text(
                        username.firstOrNull()?.uppercase() ?: "?",
                        color = FrostWhite,
                        fontSize = 21.sp,
                        fontWeight = FontWeight.Bold
                    )
                }

                Spacer(Modifier.width(14.dp))

                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        username,
                        color = FrostWhite,
                        fontSize = 16.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                    Text(
                        "Manage your profile and identity card",
                        color = MutedText,
                        fontSize = 11.sp
                    )
                }

                Text("›", color = SoftRose, fontSize = 27.sp)
            }
        }

        Spacer(Modifier.height(25.dp))

        Text(
            "PREFERENCES",
            color = SoftRose,
            fontSize = 11.sp,
            fontWeight = FontWeight.Bold,
            letterSpacing = 1.5.sp
        )

        Spacer(Modifier.height(10.dp))

        SettingsItem(
            icon = "◐",
            title = "Appearance",
            subtitle = "Dark theme · Default",
            onClick = {}
        )

        Spacer(Modifier.height(9.dp))

        SettingsItem(
            icon = "◈",
            title = "Privacy & Security",
            subtitle = "Privacy information and security details",
            onClick = {}
        )

        Spacer(Modifier.height(25.dp))

        Text(
            "INFORMATION",
            color = SoftRose,
            fontSize = 11.sp,
            fontWeight = FontWeight.Bold,
            letterSpacing = 1.5.sp
        )

        Spacer(Modifier.height(10.dp))

        SettingsItem(
            icon = "✦",
            title = "About LIFELINK",
            subtitle = "Learn about the project",
            onClick = {}
        )

        Spacer(Modifier.weight(1f))

        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(bottom = 22.dp),
            horizontalAlignment = Alignment.CenterHorizontally
        ) {
            Text(
                "LIFELINK",
                color = SoftRose,
                fontSize = 12.sp,
                fontWeight = FontWeight.Bold,
                letterSpacing = 3.sp
            )
            Spacer(Modifier.height(4.dp))
            Text(
                "Your identity. Your network. Your connection.",
                color = MutedText,
                fontSize = 10.sp
            )
        }
    }
}

// ------------------------------------------------------------
// SETTINGS ITEM
// ------------------------------------------------------------

@Composable
private fun SettingsItem(
    icon: String,
    title: String,
    subtitle: String,
    onClick: () -> Unit
) {
    Card(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onClick),
        shape = RoundedCornerShape(16.dp),
        colors = CardDefaults.cardColors(containerColor = SurfaceDark)
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 15.dp, vertical = 16.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Box(
                modifier = Modifier
                    .size(39.dp)
                    .clip(RoundedCornerShape(12.dp))
                    .background(SurfaceElevated),
                contentAlignment = Alignment.Center
            ) {
                Text(icon, color = SoftRose, fontSize = 20.sp)
            }

            Spacer(Modifier.width(13.dp))

            Column(modifier = Modifier.weight(1f)) {
                Text(
                    title,
                    color = FrostWhite,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.SemiBold
                )
                Spacer(Modifier.height(3.dp))
                Text(
                    subtitle,
                    color = MutedText,
                    fontSize = 11.sp
                )
            }

            Text("›", color = SoftRose, fontSize = 25.sp)
        }
    }
}
