// Values are drawn as stored, also on a phone set to a language read from right to left.

package app.vaultbadger.fill.ui

import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextDirection

/** For passwords, codes, user names, addresses and keys: always left to right. */
fun TextStyle.leftToRight() = copy(textDirection = TextDirection.Ltr)

/** For what may be words of either kind: the text's own direction, left to right for bare digits and signs. */
fun TextStyle.ownDirection() = copy(textDirection = TextDirection.ContentOrLtr)
