use super::*;

#[test]
fn payload_version_is_checked_before_decoding_event_shape() {
    assert!(matches!(
        decode::<Event>(r#"{"version":2}"#),
        Err(Error::UnsupportedVersion { version: 2 })
    ));
    assert!(matches!(
        decode::<Event>(r#"{"version":1,"data":null}"#),
        Err(Error::Json { .. })
    ));
    assert!(matches!(decode::<Event>(r#"{}"#), Err(Error::Json { .. })));
}

#[test]
fn versioned_receipt_round_trips() {
    let value = vec![1_i64, 2, 3];
    assert_eq!(
        decode::<Vec<i64>>(&encode(&value).expect("encode")).expect("decode"),
        value
    );
}

#[derive(Debug, Snafu)]
enum TransactionTestError {
    #[snafu(display("storage failed"))]
    Storage { source: Error },
    #[snafu(display("operation rejected"))]
    Rejected,
}

impl From<Error> for TransactionTestError {
    fn from(source: Error) -> Self {
        Self::Storage { source }
    }
}

#[test]
fn selfreg_handle_commits_receipts_and_rolls_back_operation_errors() {
    use crate::{data_directory::DataDirectory, store::Store};
    let directory = tempfile::tempdir().expect("isolated database");
    let mut store = Store::open(&DataDirectory::new(directory.path())).expect("store");
    let committed: RequestId = "10000000-0000-4000-8000-000000000001"
        .parse()
        .expect("request");
    let rejected: RequestId = "10000000-0000-4000-8000-000000000002"
        .parse()
        .expect("request");
    let mut database = store.selfreg();
    database
        .immediate::<_, TransactionTestError>(|tx| {
            tx.insert_request(
                &committed,
                "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                UtcMillis::new(1),
                None,
            )?;
            tx.save_receipt(&committed, &vec![1_i64, 2])?;
            Ok(())
        })
        .expect("commit");
    let receipt = database
        .request(&committed)
        .expect("read")
        .expect("committed request");
    assert_eq!(
        decode::<Vec<i64>>(&receipt.receipt).expect("receipt"),
        vec![1, 2]
    );
    let result = database.immediate::<(), TransactionTestError>(|tx| {
        tx.insert_request(
            &rejected,
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            UtcMillis::new(2),
            None,
        )?;
        Err(TransactionTestError::Rejected)
    });
    assert!(matches!(result, Err(TransactionTestError::Rejected)));
    assert!(
        database
            .request(&rejected)
            .expect("read after rollback")
            .is_none()
    );
}

#[test]
fn selfreg_handle_maps_begin_failures_without_sql_error_bounds_on_the_caller() {
    use crate::{data_directory::DataDirectory, store::Store};
    let directory = tempfile::tempdir().expect("isolated database");
    let mut store = Store::open(&DataDirectory::new(directory.path())).expect("store");
    store
        .selfreg()
        .transaction::<_, TransactionTestError>(|tx| {
            let mut nested = SelfregDb {
                access: SelfregTx {
                    connection: tx.connection,
                },
            };
            let result = nested.immediate::<(), TransactionTestError>(|_| {
                panic!("nested IMMEDIATE transaction must reject before executing")
            });
            assert!(matches!(
                result,
                Err(TransactionTestError::Storage {
                    source: Error::Database {
                        source: diesel::result::Error::AlreadyInTransaction
                    }
                })
            ));
            Ok(())
        })
        .expect("outer transaction");
}

#[test]
fn selfreg_handle_maps_commit_failures_and_rolls_back_the_request() {
    use crate::{data_directory::DataDirectory, store::Store};
    use diesel::connection::SimpleConnection as _;
    let directory = tempfile::tempdir().expect("isolated database");
    let mut store = Store::open(&DataDirectory::new(directory.path())).expect("store");
    let request: RequestId = "10000000-0000-4000-8000-000000000003"
        .parse()
        .expect("request");
    let mut database = store.selfreg();
    let result = database.immediate::<_, TransactionTestError>(|tx| {
        tx.connection
            .batch_execute("PRAGMA defer_foreign_keys=ON;")
            .map_err(Error::from)?;
        tx.insert_request(
            &request,
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            UtcMillis::new(3),
            Some(i64::MAX),
        )?;
        Ok(())
    });
    assert!(matches!(
        result,
        Err(TransactionTestError::Storage {
            source: Error::Database { .. }
        })
    ));
    assert!(
        database
            .request(&request)
            .expect("read after failed commit")
            .is_none()
    );
}
