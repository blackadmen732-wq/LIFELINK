
package app.lifelink.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.lifelink.ui.FrostWhite
import app.lifelink.ui.MutedText
import app.lifelink.ui.ElectricRaspberry

@Composable
fun ChatHeader(
    contactName: String?,
    onAddContact: () -> Unit,
    onCopyCard: () -> Unit
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Box(
            modifier = Modifier
                .size(46.dp)
                .clip(CircleShape)
                .background(Color(0xFF29283B)),
            contentAlignment = Alignment.Center
        ) {
            Text(
                text = contactName?.firstOrNull()?.uppercase() ?: "L",
                color = ElectricRaspberry,
                fontSize = 20.sp,
                fontWeight = FontWeight.Bold
            )
        }

        Spacer(Modifier.width(12.dp))

        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = contactName ?: "LIFELINK",
                color = FrostWhite,
                fontSize = 17.sp,
                fontWeight = FontWeight.SemiBold
            )
            Text(
                text = if (contactName != null) "Contact" else "Offline. Together.",
                color = MutedText,
                fontSize = 12.sp
            )
        }

        TextButton(onClick = onCopyCard) {
            Text("My card", color = FrostWhite, fontSize = 12.sp)
        }

        TextButton(onClick = onAddContact) {
            Text("+", color = ElectricRaspberry, fontSize = 23.sp)
        }
    }
}
