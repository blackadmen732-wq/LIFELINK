
package app.lifelink.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.lifelink.ChatLine
import app.lifelink.ui.*

@Composable
fun MessageBubble(line: ChatLine) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = if (line.mine) {
            Arrangement.End
        } else {
            Arrangement.Start
        }
    ) {
        Column(
            modifier = Modifier
                .widthIn(max = 310.dp)
                .clip(
                    RoundedCornerShape(
                        topStart = 20.dp,
                        topEnd = 20.dp,
                        bottomStart = if (line.mine) 20.dp else 5.dp,
                        bottomEnd = if (line.mine) 5.dp else 20.dp
                    )
                )
                .then(
                    if (line.mine) {
                        Modifier.background(OutgoingBubble)
                    } else {
                        Modifier.background(IncomingBubble)
                    }
                )
                .padding(horizontal = 15.dp, vertical = 11.dp)
        ) {
            Text(
                text = line.text,
                color = FrostWhite,
                fontSize = 14.sp
            )

            val metadata = if (line.mine) {
                line.state
            } else if (line.hops > 1) {
                "Via ${line.hops} hops"
            } else {
                ""
            }

            if (metadata.isNotBlank()) {
                Spacer(Modifier.height(5.dp))
                Text(
                    text = metadata,
                    color = SoftRose,
                    fontSize = 10.sp,
                    modifier = Modifier.align(Alignment.End)
                )
            }
        }
    }
}
