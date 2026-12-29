package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.loomis.mobile.core.Call
import com.loomis.mobile.ui.model.Billed
import com.loomis.mobile.ui.model.Billing
import com.loomis.mobile.ui.model.BudgetData
import com.loomis.mobile.ui.model.Expense
import com.loomis.mobile.ui.parts.ChipButton
import com.loomis.mobile.ui.parts.Clear
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.DaySheet
import com.loomis.mobile.ui.parts.DayTile
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Plain
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.Written
import com.loomis.mobile.ui.parts.layoutOut
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.parts.shortDay
import com.loomis.mobile.ui.parts.soft
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.type

/** The sheets of a budget page. */
internal sealed interface BudgetOver {
    /** With what was typed before, when a question about it was answered with no. */
    class Budget(val money: String? = null, val hours: String? = null) : BudgetOver

    /** Whether a budget whose field was emptied should go. Null for the one that was left alone. */
    class Clear(val money: String?, val hours: String?) : BudgetOver

    data object Billing : BudgetOver

    /** A new one when [id] is null. */
    class Expense(val id: String?) : BudgetOver

    class RemoveExpense(val id: String) : BudgetOver

    class Rate(val user: String) : BudgetOver
}

@Composable
internal fun BudgetSheets(data: BudgetData, sheets: Sheets<BudgetOver>) {
    when (val over = sheets.open) {
        null -> Unit
        is BudgetOver.Budget -> BudgetSheet(data, over, sheets)
        is BudgetOver.Clear -> ClearSheet(data, over, sheets)
        BudgetOver.Billing -> {
            // A newer way of billing is not this app's to change.
            val was = remember { data.billing }
            if (was == null) LaunchedEffect(Unit) { sheets.closed() } else BillingSheet(data, was, sheets::closed)
        }
        is BudgetOver.Expense -> {
            // Someone else may remove it while it is open here; what is typed stays then.
            val was = remember { data.expenses.find { it.id == over.id } }
            if (was == null && over.id != null) LaunchedEffect(Unit) { sheets.closed() } else ExpenseSheet(data, was, sheets)
        }
        is BudgetOver.RemoveExpense -> {
            val actions = LocalActions.current
            Confirm("Remove this expense?", "It no longer counts in what the project has spent.", "Remove", { actions.send(Call.RemoveExpense(over.id), "Expense removed") }, sheets::closed)
        }
        is BudgetOver.Rate -> {
            val rated = data.rates.find { it.person.id == over.user }
            if (rated == null) {
                LaunchedEffect(Unit) { sheets.closed() }
            } else {
                RateSheet(rated.person, data.today, data.currency, rated.rate, listOfNotNull(rated.rate), data.project, null, null, sheets::closed)
            }
        }
    }
}

/** What was typed over [was]; null when it was left alone, so that it stays as others have made it since. */
internal fun String.over(was: String): String? = takeIf { it != was }

/** [mine] when it was changed from [was], or else what it is [now]. */
internal fun <T : Any> kept(mine: T, was: T?, now: T?): T = if (mine == was) now ?: mine else mine

/** A name over a field for an amount, and what to know about it below. */
@Composable
internal fun Typed(name: String, value: String, onChange: (String) -> Unit, hint: String, about: String? = null, keyboard: KeyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal)) =
    Column(verticalArrangement = Arrangement.spacedBy(7.dp)) {
        Text(name, Modifier.clearAndSetSemantics { }.padding(start = 2.dp), style = type(14.5f, Medium))
        Plain(value, onChange, hint, type(17f, Medium, figures = true), Modifier.soft(), keyboard, { }, name)
        if (about != null) Quiet(about, Modifier.padding(start = 2.dp), 13.5f)
    }

@Composable
private fun BudgetSheet(data: BudgetData, over: BudgetOver.Budget, sheets: Sheets<BudgetOver>) {
    val sending = rememberOnce()
    val haptics = LocalHaptics.current
    val hadMoney = rememberSaveable { data.money?.budget?.typed.orEmpty() }
    val hadHours = rememberSaveable { data.hours.budget?.typed.orEmpty() }
    var money by rememberSaveable { mutableStateOf(over.money ?: hadMoney) }
    var hours by rememberSaveable { mutableStateOf(over.hours ?: hadHours) }
    val typed = money.over(hadMoney) to hours.over(hadHours)
    var done by remember { mutableStateOf(false) }
    Written({ !done && typed != (null to null) }, sheets::closed) { closed ->
        Sheet("Budget of ${data.project.name}", closed) { close ->
            fun save() {
                val (newMoney, newHours) = typed
                if (newMoney == null && newHours == null) return close()
                if (newMoney?.isBlank() == true || newHours?.isBlank() == true) {
                    done = true
                    sheets.show(BudgetOver.Clear(newMoney, newHours))
                    return close()
                }
                sending.send(Call.SetBudget(data.project.id, newHours, newMoney), "Budget of ${data.project.name} saved") {
                    haptics.confirm()
                    done = true
                    close()
                }
            }
            Form({ MainButton("Save", ::save, enabled = !sending.busy) }) {
                if (data.money != null) Typed("Money", money, { money = it }, "Like 5,000", "${data.money.used} spent so far, in ${data.currency}.")
                Typed("Hours", hours, { hours = it }, "Like 120 or 37h 30m", "${data.hours.used} logged so far.", KeyboardOptions.Default)
                Quiet("Leave ${if (data.money != null) "a budget" else "it"} empty to have none.", size = 14f)
            }
        }
    }
}

@Composable
private fun ClearSheet(data: BudgetData, over: BudgetOver.Clear, sheets: Sheets<BudgetOver>) {
    val actions = LocalActions.current
    var sure by remember { mutableStateOf(false) }
    Confirm(
        "Remove a budget of ${data.project.name}?",
        "A field is empty, so nothing is measured against that budget any more.",
        "Remove",
        {
            sure = true
            // What cannot be saved, like letters for an amount, goes back to where it was typed.
            actions.send(Call.SetBudget(data.project.id, over.hours, over.money), "Budget of ${data.project.name} saved", failed = { sheets.show(BudgetOver.Budget(over.money, over.hours)) })
        },
        {
            if (!sure) sheets.show(BudgetOver.Budget(over.money, over.hours))
            sheets.closed()
        },
        no = "Go back",
    )
}

@Composable
private fun BillingSheet(data: BudgetData, was: Billing, onClosed: () -> Unit) {
    val sending = rememberOnce()
    val haptics = LocalHaptics.current
    val hadFee = rememberSaveable { data.fee?.typed.orEmpty() }
    var billing by rememberSaveable { mutableStateOf(was) }
    var fee by rememberSaveable { mutableStateOf(hadFee) }
    var done by remember { mutableStateOf(false) }
    val changed = billing != was || billing == Billing.FixedFee && fee != hadFee
    Written({ !done && changed }, onClosed) { closed ->
        Sheet("How does it bill?", closed) { close ->
            fun save() {
                if (!changed) return close()
                sending.send(Call.SetBudget(data.project.id, billed = Billed(billing, fee)), "${data.project.name}: ${billing.title.lowercase()}") {
                    haptics.confirm()
                    done = true
                    close()
                }
            }
            Form({ MainButton("Save", ::save, enabled = !sending.busy) }) {
                Column(Modifier.selectableGroup().layoutOut(12.dp)) {
                    Billing.entries.forEach { each ->
                        SheetRow(each.title, each.about, chosen = each == billing) {
                            haptics.tick()
                            billing = each
                        }
                    }
                }
                if (billing == Billing.FixedFee) Typed("Fee", fee, { fee = it }, "Like 12,000", "The whole price, in ${data.currency}.")
            }
        }
    }
}

/** A new expense, or [was] to change. */
@Composable
private fun ExpenseSheet(data: BudgetData, was: Expense?, sheets: Sheets<BudgetOver>) {
    val sending = rememberOnce()
    val haptics = LocalHaptics.current
    var amount by rememberSaveable { mutableStateOf(was?.amount?.typed.orEmpty()) }
    var category by rememberSaveable { mutableStateOf(was?.category.orEmpty()) }
    var note by rememberSaveable { mutableStateOf(was?.note.orEmpty()) }
    var day by rememberSaveable { mutableIntStateOf(was?.day ?: data.today) }
    var billable by rememberSaveable { mutableStateOf(was?.billable ?: (data.billing == Billing.TimeMaterials)) }
    var dating by rememberSaveable { mutableStateOf(false) }
    var done by remember { mutableStateOf(false) }
    val before = remember { listOf(amount, category, note, day, billable) }
    Written({ !done && listOf(amount, category, note, day, billable) != before }, sheets::closed) { closed ->
        Sheet(if (was == null) "New expense" else "Expense", closed) { close ->
            fun save() {
                // What was left alone stays as others have made it since.
                val now = data.expenses.find { it.id == was?.id }
                sending.send(
                    Call.SaveExpense(
                        data.project.id,
                        was?.id,
                        day,
                        kept(amount, was?.amount?.typed, now?.amount?.typed),
                        kept(category, was?.category, now?.category),
                        kept(note, was?.note, now?.note),
                        kept(billable, was?.billable, now?.billable),
                    ),
                    if (was == null) "Expense added" else "Expense saved",
                ) {
                    haptics.confirm()
                    done = true
                    close()
                }
            }
            Form({ MainButton(if (was == null) "Add expense" else "Save", ::save, enabled = !sending.busy) }) {
                Typed("Amount", amount, { amount = it }, "Like 125.50", "In ${data.currency}.")
                Typed("What for", category, { category = it }, "Like Software", keyboard = KeyboardOptions(KeyboardCapitalization.Sentences))
                val offered = data.categories.filter { it != category }.take(OFFERED)
                if (offered.isNotEmpty()) {
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        offered.forEach { each -> ChipButton(each, false, { category = each }) }
                    }
                }
                Typed("Note", note, { note = it }, "Optional", keyboard = KeyboardOptions(KeyboardCapitalization.Sentences))
                DayTile("Paid on", shortDay(day, data.today)) { dating = true }
                Column(Modifier.layoutOut(12.dp)) {
                    SheetRow("Billable", "The client pays this back, so it counts as revenue.", turned = billable) {
                        haptics.toggle(!billable)
                        billable = !billable
                    }
                    if (was != null) {
                        SheetRow("Remove expense", color = LoomisTheme.colors.bad.text) {
                            done = true
                            sheets.show(BudgetOver.RemoveExpense(was.id))
                            close()
                        }
                    }
                }
            }
        }
        if (dating) DaySheet("When was it paid?", day, data.today, { if (it != null) day = it }, { dating = false }, past = true, needed = true)
    }
}

private const val OFFERED = 6
