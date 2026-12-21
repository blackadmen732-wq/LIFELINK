
package app.lifelink.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.lifelink.ui.ElectricRaspberry
import app.lifelink.ui.FrostWhite
import app.lifelink.ui.MutedText

@Composable
fun ConnectionBanner(connectedDevices: Int) {
    val active = connectedDevices > 0

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 8.dp)
            .clip(RoundedCornerShape(24.dp))
            .background(Color(0xFF291326))
            .padding(16.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(
            text = if (active) "⌁" else "○",
            color = ElectricRaspberry,
            fontSize = 27.sp
        )

        Spacer(Modifier.width(14.dp))

        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = if (active) "LIFELINK is active"
                else "No connected devices",
                color = FrostWhite,
                fontWeight = FontWeight.SemiBold,
                fontSize = 14.sp
            )

            Text(
                text = if (active) {
                    "$connectedDevices connected device(s)"
                } else {
                    "Messages can wait until a connection is available"
                },
                color = MutedText,
                fontSize = 11.sp
            )
        }

        Box(
            modifier = Modifier
                .size(9.dp)
                .clip(RoundedCornerShape(50))
                .background(if (active) Color(0xFF36D17C) else MutedText)
        )
    }
}
