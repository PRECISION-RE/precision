use super::Expectation;
use super::container_state::ContainerState;

pub(super) const fn expectation_for(state: Option<ContainerState>) -> Expectation {
    match state {
        None | Some(ContainerState::ArrayValue | ContainerState::ObjectValue) => Expectation::Value,
        Some(ContainerState::ArrayFirst) => Expectation::ValueOrArrayEnd,
        Some(ContainerState::ArrayComma) => Expectation::CommaOrArrayEnd,
        Some(ContainerState::ObjectFirst) => Expectation::KeyOrObjectEnd,
        Some(ContainerState::ObjectKey) => Expectation::Key,
        Some(ContainerState::ObjectColon) => Expectation::Colon,
        Some(ContainerState::ObjectComma) => Expectation::CommaOrObjectEnd,
    }
}
