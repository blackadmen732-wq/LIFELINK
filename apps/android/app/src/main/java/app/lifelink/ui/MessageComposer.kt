
package app.lifelink.ui.components

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.lifelink.ui.*

@Composable
fun MessageComposer(
    value: String,
    onValueChange: (String) -> Unit,
    onSend: () -> Unit,
    enabled: Boolean
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 14.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        OutlinedTextField(
            value = value,
            onValueChange = onValueChange,
            modifier = Modifier.weight(1f),
            enabled = enabled,
            placeholder = {
                Text("Type a message...", color = MutedText, fontSize = 13.sp)
            },
            shape = RoundedCornerShape(28.dp),
            maxLines = 4,
            colors = TextFieldDefaults.colors(
                focusedContainerColor = SurfaceDark,
                unfocusedContainerColor = SurfaceDark,
                disabledContainerColor = SurfaceDark,
                focusedTextColor = FrostWhite,
                unfocusedTextColor = FrostWhite,
                focusedIndicatorColor = ElectricRaspberry,
                unfocusedIndicatorColor = SurfaceElevated
            )
        )

        Spacer(Modifier.width(9.dp))

        Button(
            onClick = onSend,
            enabled = enabled && value.isNotBlank(),
            shape = RoundedCornerShape(50),
            contentPadding = PaddingValues(0.dp),
            modifier = Modifier.size(48.dp),
            colors = ButtonDefaults.buttonColors(
                containerColor = ElectricRaspberry,
                disabledContainerColor = SurfaceElevated
            )
        ) {
            Text("➤", fontSize = 21.sp, color = FrostWhite)
        }
    }
}
