import {useState} from "react";
import type {FormEvent} from "react";
import Field from "../../components/auth/Field.tsx";
import FormAlert from "../../components/auth/FormAlert.tsx";
import {messageFor} from "../../api/errors.ts";
import {deleteAccount} from "../../api/auth.ts";

// On this form a wrong password is the only sign-in failure, so it gets its own wording.
const DELETE_OVERRIDES = {invalid_credentials: "That password is not right."};

interface Props {
    // Called once the deletion is scheduled, with its purge date. The server has already ended every session.
    onDeleted: (purgeAt: string) => void;
}

// Deleting the account: confirmed by typing DELETE, and by the password for an account that has one.
export default function DeleteAccountCard({onDeleted}: Props) {
    const [open, setOpen] = useState(false);
    const [password, setPassword] = useState("");
    const [confirm, setConfirm] = useState("");
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState<string | null>(null);

    async function onSubmit(event: FormEvent<HTMLFormElement>) {
        event.preventDefault();
        if (busy || confirm !== "DELETE") return;
        setBusy(true);
        setError(null);
        try {
            const scheduled = await deleteAccount(password);
            onDeleted(scheduled.deletion_purge_at);
        } catch (err) {
            setError(messageFor(err, DELETE_OVERRIDES));
            setBusy(false);
        }
    }

    return (
        <section className="acct-section" aria-labelledby="acct-delete">
            <h2 className="acct-subtitle" id="acct-delete">Delete account</h2>
            <p className="acct-status">
                Your account is disabled at once and any subscription is cancelled. After 30 days it is deleted with
                its cloud instances, friendships and shares. Sign in again before then to keep it. Friends keep their
                own copies of instances you shared.
            </p>
            {!open ? (
                <button className="btn btn-ghost acct-submit" type="button" onClick={() => setOpen(true)}>
                    Delete my account...
                </button>
            ) : (
                <form className="acct-form" onSubmit={onSubmit} aria-busy={busy} noValidate>
                    <Field
                        label="Password"
                        type="password"
                        name="delete-password"
                        autoComplete="current-password"
                        hint="Leave empty if you sign in with Google, GitHub or Microsoft."
                        value={password}
                        onChange={(e) => setPassword(e.target.value)}
                    />
                    <Field
                        label='Type "DELETE" to confirm'
                        type="text"
                        name="delete-confirm"
                        autoComplete="off"
                        required
                        value={confirm}
                        onChange={(e) => setConfirm(e.target.value)}
                    />
                    <FormAlert message={error}/>
                    <button className="btn btn-ghost acct-submit" type="submit" disabled={busy || confirm !== "DELETE"}>
                        {busy && <span className="acct-spinner" aria-hidden="true"/>}
                        {busy ? "Deleting..." : "Delete account"}
                    </button>
                </form>
            )}
        </section>
    );
}
